use scoria::mcp::{McpClient, McpConfig};
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

struct Fixture {
    root: PathBuf,
    child: Child,
}
impl Fixture {
    fn new(delay: bool) -> Self {
        Self::with_retry(delay, "25")
    }
    fn with_retry(delay: bool, retry: &str) -> Self {
        let root = std::env::temp_dir().join(format!("scoria-mcp-sse-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let child = Command::new("python3")
            .arg("-u")
            .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp_sse.py"))
            .arg(root.join("port"))
            .env("SCORIA_MCP_TEST_LOG", root.join("events.jsonl"))
            .env("SCORIA_MCP_SSE_RETRY", retry)
            .env(
                "SCORIA_MCP_SSE_ENDPOINT_DELAY",
                if delay { "4" } else { "0" },
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let fixture = Self { root, child };
        let start = Instant::now();
        while !fixture.root.join("port").exists() {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }
        fixture
    }
    fn url(&self, path: &str) -> String {
        format!(
            "http://127.0.0.1:{}{path}",
            fs::read_to_string(self.root.join("port")).unwrap()
        )
    }
    fn config(&self, transport: &str, path: &str) -> McpConfig {
        McpConfig {
            trusted: true,
            transport: transport.into(),
            url: self.url(path),
            headers: std::collections::BTreeMap::from([(
                "X-Fixture-Token".into(),
                "owned-token".into(),
            )]),
            ..McpConfig::default()
        }
    }
    fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.root.join("events.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn legacy_sse_matches_actual_reference_sdk_and_reconnects_owned_stream() {
    for (transport, retry) in [
        ("sse", "25"),
        ("auto", "25"),
        ("sse", "184467440737095516150"),
    ] {
        let oracle = Fixture::with_retry(false, retry);
        let output = Command::new("node")
            .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/mcp_sse.cjs"))
            .arg(oracle.url("/sse"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
        let fixture = Fixture::with_retry(false, retry);
        let client = McpClient::connect(fixture.config(transport, "/sse"), vec![]).unwrap();
        let cancel = AtomicBool::new(false);
        assert_eq!(client.snapshot().unwrap()["activeTransport"], "sse");
        let actual = json!({"echo":client.call_tool("echo",json!({"text":"火山 🦆"}),&cancel).unwrap(),"resource":client.read_resource("fixture://notes",&cancel).unwrap(),"prompt":client.get_prompt("greet",json!({"name":"Duck"}),&cancel).unwrap(),"resumed":client.call_tool("reconnect",json!({}),&cancel).unwrap()});
        assert_eq!(actual, expected, "{transport}");
        client.disconnect().unwrap();
        let events = fixture.events();
        assert!(events.iter().any(|e| {
            e["http"] == "GET"
                && e["last_id"]
                    .as_str()
                    .is_some_and(|v| v.starts_with("owned-"))
        }));
        assert!(
            events
                .iter()
                .filter(|e| e["http"] == "GET" || e["http"] == "POST")
                .all(|e| e["token"] == "owned-token")
        );
        assert!(
            events.iter().any(
                |e| e["method"] == "notifications/initialized" && e["protocol"] == "2025-06-18"
            )
        );
        assert!(
            events
                .iter()
                .any(|e| e["http"] == "GET" && e["accept"] == "text/event-stream")
        );
    }
}
#[test]
fn sse_connection_and_pending_call_cancel_without_detached_session() {
    let fixture = Fixture::new(true);
    let config = fixture.config("sse", "/sse");
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let worker =
        thread::spawn(move || McpClient::connect_cancellable(config, vec![], &worker_cancel));
    let start = Instant::now();
    while !fixture.events().iter().any(|e| e["http"] == "GET") {
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(10));
    }
    cancel.store(true, Ordering::Release);
    assert!(
        worker
            .join()
            .unwrap()
            .err()
            .unwrap()
            .to_string()
            .contains("cancelled")
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    let fixture = Fixture::new(false);
    let client = Arc::new(McpClient::connect(fixture.config("sse", "/sse"), vec![]).unwrap());
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    let worker_client = client.clone();
    let worker = thread::spawn(move || worker_client.call_tool("hang", json!({}), &worker_cancel));
    let start = Instant::now();
    while !fixture.events().iter().any(|e| e["method"] == "tools/call") {
        assert!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(10));
    }
    cancel.store(true, Ordering::Release);
    assert!(
        worker
            .join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    client.disconnect().unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(
        fixture
            .events()
            .iter()
            .any(|e| e["method"] == "notifications/cancelled")
    );
}
#[test]
fn sse_rejects_cross_origin_endpoint_and_redirect_before_posting() {
    for path in ["/cross-endpoint", "/redirect"] {
        let fixture = Fixture::new(false);
        assert!(McpClient::connect(fixture.config("sse", path), vec![]).is_err());
        assert!(!fixture.events().iter().any(|e| e["http"] == "POST"));
    }
}
