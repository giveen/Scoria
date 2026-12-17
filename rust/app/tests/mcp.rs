use scoria::mcp::{McpClient, McpConfig, tool_name};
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
    path: PathBuf,
    http: Option<Child>,
}
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-mcp-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self { path, http: None }
    }
    fn log(&self) -> PathBuf {
        self.path.join("events.jsonl")
    }
    fn script(&self) -> String {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/mcp_server.py")
            .to_string_lossy()
            .into_owned()
    }
    fn config(&self) -> McpConfig {
        let mut config = McpConfig {
            id: "fixture".into(),
            name: "Fixture".into(),
            trusted: true,
            command: "python3".into(),
            args: vec!["-u".into(), self.script()],
            cwd: self.path.to_string_lossy().into_owned(),
            ..McpConfig::default()
        };
        config.env.insert(
            "SCORIA_MCP_TEST_LOG".into(),
            self.log().to_string_lossy().into_owned(),
        );
        config
    }
    fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }
    fn start_http(&mut self) -> String {
        let port = self.path.join("port");
        self.http = Some(
            Command::new("python3")
                .args(["-u", &self.script(), "--http", &port.to_string_lossy()])
                .env("SCORIA_MCP_TEST_LOG", self.log())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let start = Instant::now();
        while !port.exists() {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }
        format!("http://127.0.0.1:{}/mcp", fs::read_to_string(port).unwrap())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(mut child) = self.http.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[test]
fn imported_and_disabled_mcp_commands_are_inert() {
    let fixture = Fixture::new();
    let mut config = fixture.config();
    config.trusted = false;
    assert!(
        McpClient::connect(config.clone(), vec![])
            .err()
            .unwrap()
            .to_string()
            .contains("Approve")
    );
    config.trusted = true;
    config.enabled = false;
    assert!(
        McpClient::connect(config, vec![])
            .err()
            .unwrap()
            .to_string()
            .contains("disabled")
    );
    assert!(!fixture.log().exists());
    assert_eq!(
        tool_name("Local server!", "read.file"),
        "mcp__Local_server__read_file"
    );
}

#[test]
fn stdio_mcp_initializes_discovers_pages_calls_resources_prompts_and_notifies() {
    let fixture = Fixture::new();
    let mut config = fixture.config();
    config.disabled_tools = vec!["blocked".into()];
    let client = McpClient::connect(config, vec![fixture.path.clone()]).unwrap();
    let cancel = AtomicBool::new(false);
    assert_eq!(
        client.snapshot().unwrap()["serverInfo"]["name"],
        "scoria-fixture"
    );
    let tools = client.tools(&cancel).unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], "echo");
    let result = client
        .call_tool("echo", json!({"text":"火山 🦆"}), &cancel)
        .unwrap();
    assert_eq!(result["content"][0]["text"], "{\"text\": \"火山 🦆\"}");
    assert!(client.call_tool("blocked", json!({}), &cancel).is_err());
    assert_eq!(
        client.resources(&cancel).unwrap()[0]["uri"],
        "fixture://notes"
    );
    assert_eq!(
        client.resource_templates(&cancel).unwrap()[0]["uriTemplate"],
        "fixture://notes/{id}"
    );
    assert_eq!(
        client.read_resource("fixture://notes", &cancel).unwrap()["contents"][0]["text"],
        "Fixture text 火山"
    );
    assert_eq!(client.prompts(&cancel).unwrap()[0]["name"], "greet");
    assert_eq!(
        client
            .get_prompt("greet", json!({"name":"Scoria"}), &cancel)
            .unwrap()["messages"][0]["content"]["text"],
        "Hello Scoria"
    );
    assert!(client.revision() > 0);
    assert!(
        client
            .events()
            .unwrap()
            .iter()
            .any(|value| value["type"] == "tools_changed")
    );
    client.disconnect().unwrap();
    let events = fixture.events();
    assert!(
        events
            .iter()
            .any(|event| event["method"] == "notifications/initialized")
    );
    assert!(events.iter().any(|event| {
        event["roots"]
            .as_array()
            .is_some_and(|roots| roots.len() == 1)
    }));
    #[cfg(target_os = "linux")]
    {
        let pid = events
            .iter()
            .find_map(|event| event["started"].as_u64())
            .unwrap();
        assert!(
            !PathBuf::from(format!("/proc/{pid}")).exists(),
            "MCP child must exit at disconnect"
        );
    }
}

#[test]
fn mcp_cancellation_sends_real_notification_and_keeps_session_usable() {
    let fixture = Fixture::new();
    let client = McpClient::connect(fixture.config(), vec![]).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let trigger = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        flag.store(true, Ordering::Release);
    });
    let started = Instant::now();
    let error = client.call_tool("hang", json!({}), &cancel).unwrap_err();
    trigger.join().unwrap();
    assert!(error.to_string().contains("cancelled"));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(
        client
            .call_tool("echo", json!({}), &AtomicBool::new(false))
            .is_ok()
    );
    client.disconnect().unwrap();
    assert!(
        fixture
            .events()
            .iter()
            .any(|event| event["method"] == "notifications/cancelled")
    );
}

#[test]
fn streamable_http_mcp_preserves_sessions_and_custom_headers() {
    let mut fixture = Fixture::new();
    let url = fixture.start_http();
    let mut config = fixture.config();
    config.transport = "http".into();
    config.url = url;
    config
        .headers
        .insert("x-fixture-token".into(), "fixture-only".into());
    let client = McpClient::connect(config, vec![]).unwrap();
    let cancel = AtomicBool::new(false);
    assert_eq!(client.tools(&cancel).unwrap().len(), 2);
    assert!(
        client
            .call_tool("echo", json!({"http":true}), &cancel)
            .unwrap()["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("http")
    );
    assert_eq!(client.resources(&cancel).unwrap().len(), 1);
    assert_eq!(client.prompts(&cancel).unwrap().len(), 1);
    client.disconnect().unwrap();
    let events = fixture.events();
    assert!(events.iter().any(|event| event["http"] == "POST"
        && event["method"] == "tools/call"
        && event["session"] == "fixture-session"
        && event["token"] == "fixture-only"));
    assert!(events.iter().any(|event| event["http"] == "DELETE"));
}
