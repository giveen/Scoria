use scoria::{
    mcp::{McpConfig, settings},
    mcp_config,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

fn oracle(jobs: Value) -> Value {
    let mut child = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/mcp_settings.cjs"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(jobs.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn original_settings_card_captions_counts_and_transport_are_preserved() {
    let cases = [
        json!({"name":"Filesystem","transport":"stdio","command":"node","args":["a b","","<file>"],"status":"connected","activeTransport":"stdio","serverInfo":{"version":"1.2"},"tools":[{"name":"read"},{"name":"write"}],"disabledTools":["write"],"resources":[{}],"prompts":[{},{}]}),
        json!({"name":"HTTP","transport":"auto","url":"http://127.0.0.1/mcp?x=1&y=2","status":"disconnected","tools":[]}),
        json!({"name":"SSE","transport":"auto","url":"http://127.0.0.1/sse","activeTransport":"sse","serverInfo":{"version":2},"tools":[{"name":"echo"}],"disabledTools":["absent"]}),
        json!({"name":"Error","transport":"sse","url":"http://127.0.0.1/sse","serverInfo":{"version":0}}),
    ];
    let expected = oracle(json!(
        cases
            .iter()
            .map(|server| json!({"kind":"card","server":server}))
            .collect::<Vec<_>>()
    ));
    for (index, server) in cases.iter().enumerate() {
        let config = mcp_config::normalize(server, None);
        assert_eq!(
            settings::card(&config, server),
            expected[index],
            "case{index}"
        );
    }
}
#[test]
fn protocol_errors_match_the_original_sdk_message_without_exposing_error_data() {
    let jobs = json!([
        {"kind":"error","code":-32001,"message":"Owned fixture refused initialization","data":{"private":"fixture-only"}},
        {"kind":"error","code":-32601,"message":"Missing method"},
        {"kind":"error","code":0,"message":"Quoted \"text\"\nwith Unicode π"}
    ]);
    let expected = oracle(jobs.clone());
    for (index, job) in jobs.as_array().unwrap().iter().enumerate() {
        let data = rmcp::ErrorData::new(
            rmcp::model::ErrorCode(job["code"].as_i64().unwrap() as i32),
            job["message"].as_str().unwrap().to_owned(),
            job.get("data").cloned(),
        );
        let initialize: anyhow::Error =
            rmcp::service::ClientInitializeError::JsonRpcError(data.clone()).into();
        let request: anyhow::Error = rmcp::service::ServiceError::McpError(data).into();
        assert_eq!(settings::failure_text(&initialize), expected[index]);
        assert_eq!(
            settings::failure_text(&request.context("MCP request")),
            expected[index]
        );
    }
    assert_eq!(
        settings::failure_text(&anyhow::anyhow!("MCP connection cancelled")),
        "MCP connection cancelled"
    );
}
#[test]
fn explicit_discovery_matches_original_sources_order_duplicates_and_aliases() {
    let existing = vec![McpConfig {
        name: "KNOWN".into(),
        command: "owned-command".into(),
        ..Default::default()
    }];
    let files = json!({
        ".gemini/antigravity/mcp_config.json":{"mcpServers":{"known":{"command":"owned-command","args":["one"]},"url":{"serverUrl":"http://127.0.0.1/mcp","type":"http","environment":{"VALUE":2}}}},
        ".gemini/settings.json":{"mcp":{"gemini":{"command":["owned-gemini","prefix"],"args":"--name 'two words'","disabled":true}}},
        ".claude.json":"invalid JSON",
        ".cursor/mcp.json":{"servers":{"cursor":{"httpUrl":"http://127.0.0.1/sse","type":"sse"},"ignored":false}},
        ".config/opencode/opencode.json":{"mcp":{"open":{"command":["owned-open"],"enabled":false}}},
        ".vscode/mcp.json":{"servers":[{"command":"owned-vscode"}]}
    });
    let expected =
        oracle(json!([{"kind":"discover","files":files,"existing":existing}]))[0].clone();
    let actual = settings::DISCOVERY_FILES
        .into_iter()
        .flat_map(|(source, path)| settings::discovered(&files[path], source, &existing))
        .collect::<Vec<_>>();
    assert_eq!(json!(actual), expected);
    let root = std::env::temp_dir().join(format!("scoria-mcp-settings-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    for (path, data) in files.as_object().unwrap() {
        let dest = root.join(path);
        fs::create_dir_all(dest.parent().unwrap()).unwrap();
        fs::write(
            dest,
            data.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| data.to_string()),
        )
        .unwrap();
    }
    assert_eq!(
        json!(settings::discover(&root, &existing, &AtomicBool::new(false)).unwrap()),
        expected
    );
    assert!(settings::discover(&root, &existing, &AtomicBool::new(true)).is_err());
    let mut bytes = b"{\"mcpServers\":{\"bad".to_vec();
    bytes.push(0xff);
    bytes.extend_from_slice(b"\":{\"command\":\"owned-unicode\"}}}");
    fs::write(root.join(".claude.json"), &bytes).unwrap();
    let lossy_expected=oracle(json!([{"kind":"discover","files":files,"rawFiles":{".claude.json":bytes},"existing":existing}]))[0].clone();
    assert_eq!(
        json!(settings::discover(&root, &existing, &AtomicBool::new(false)).unwrap()),
        lossy_expected
    );
    fs::write(root.join(".claude.json"), vec![b' '; 1024 * 1024 + 1]).unwrap();
    assert!(
        settings::discover(&root, &existing, &AtomicBool::new(false))
            .unwrap_err()
            .to_string()
            .contains("1 MiB")
    );
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        fs::remove_file(root.join(".claude.json")).unwrap();
        let path =
            std::ffi::CString::new(root.join(".claude.json").as_os_str().as_bytes()).unwrap();
        assert_eq!(unsafe { nix::libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let now = std::time::Instant::now();
        assert_eq!(
            json!(settings::discover(&root, &existing, &AtomicBool::new(false)).unwrap()),
            expected
        );
        assert!(now.elapsed() < std::time::Duration::from_secs(1));
    }
    fs::remove_dir_all(root).unwrap();
}
