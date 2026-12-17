#![cfg(unix)]
#[path = "support/copilot_isolation.rs"]
mod copilot_isolation;
use scoria::{copilot, providers::ProviderConfig};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct Fixture(std::path::PathBuf);
impl Fixture {
    fn new() -> Self {
        use std::os::unix::fs::DirBuilderExt;
        let path = std::env::temp_dir().join(format!("scoria-copilot-{}", uuid::Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture(options: Value) -> (Fixture, ProviderConfig) {
    let dir = Fixture::new();
    let path = dir.path().join("copilot");
    fs::write(&path, include_str!("support/copilot_fixture.py")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(
        path.with_extension("config.json"),
        serde_json::to_vec(&options).unwrap(),
    )
    .unwrap();
    (
        dir,
        ProviderConfig {
            id: "copilot".into(),
            base_url: path.to_string_lossy().into_owned(),
            api_key: "fixture-copilot-secret".into(),
            ..Default::default()
        },
    )
}
fn logs(path: &Path) -> Vec<Value> {
    fs::read_to_string(path.join("copilot.log.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}
fn reaped(path: &Path) {
    let pid = fs::read_to_string(path.join("copilot.pid")).unwrap();
    assert!(
        !Path::new("/proc").join(pid).exists(),
        "Owned Copilot child was not reaped"
    );
}

#[test]
fn official_cli_status_models_framing_secret_transport_and_owned_lifetime() {
    if copilot_isolation::isolated(
        "official_cli_status_models_framing_secret_transport_and_owned_lifetime",
    ) {
        return;
    }
    let (dir, config) = fixture(json!({"server_request":true}));
    let cancel = AtomicBool::new(false);
    let view = copilot::status(&config, &cancel).unwrap();
    assert_eq!(view["login"], "fixture-user");
    assert_eq!(view["connected"], true);
    reaped(dir.path());
    let models = copilot::models(&config, &cancel).unwrap();
    assert_eq!(models[0]["id"], "copilot:gpt-fixture");
    assert_eq!(models[0]["vision"], true);
    reaped(dir.path());
    let records = logs(dir.path());
    let args = records[0]["args"].as_array().unwrap();
    assert!(args.contains(&json!("--headless")));
    assert!(args.contains(&json!("--no-auto-update")));
    assert!(args.contains(&json!("--auth-token-env")));
    assert!(!args.contains(&json!("fixture-copilot-secret")));
    assert_eq!(records[0]["token"], "fixture-copilot-secret");
    assert!(
        records
            .iter()
            .any(|record| record["id"] == "untrusted" && record["error"]["code"] == -32601)
    );
    assert!(
        records
            .iter()
            .any(|record| record["method"] == "models.list")
    );
    assert_eq!(scoria::providers::models(&config).unwrap(), models);
}

#[test]
fn unsupported_connect_uses_legacy_ping_without_faking_authentication() {
    if copilot_isolation::isolated(
        "unsupported_connect_uses_legacy_ping_without_faking_authentication",
    ) {
        return;
    }
    let (dir, config) = fixture(json!({"fallback":true,"authenticated":false}));
    let cancel = AtomicBool::new(false);
    let view = copilot::status(&config, &cancel).unwrap();
    assert_eq!(view["connected"], false);
    assert_eq!(view["code"], "invalid_token");
    assert!(!view.to_string().contains(&config.api_key));
    let error = copilot::models(&config, &cancel).unwrap_err().to_string();
    assert!(!error.contains(&config.api_key));
    let records = logs(dir.path());
    assert!(records.iter().any(|record| record["method"] == "ping"));
    assert!(
        !records
            .iter()
            .any(|record| record["method"] == "models.list")
    );
    reaped(dir.path());
}

#[test]
fn cancellation_bounds_stalled_handshake_and_reaps_only_owned_child() {
    if copilot_isolation::isolated(
        "cancellation_bounds_stalled_handshake_and_reaps_only_owned_child",
    ) {
        return;
    }
    for method in ["connect", "auth.getStatus"] {
        let (dir, config) = fixture(json!({"stall":method}));
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let started = Instant::now();
        let task = std::thread::spawn(move || copilot::status(&config, &flag));
        std::thread::sleep(Duration::from_millis(150));
        cancel.store(true, Ordering::Release);
        assert!(
            task.join()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        reaped(dir.path());
    }
}

#[test]
fn stalled_rpc_timeout_malformed_frame_and_error_redaction_do_not_leak_children() {
    if copilot_isolation::isolated(
        "stalled_rpc_timeout_malformed_frame_and_error_redaction_do_not_leak_children",
    ) {
        return;
    }
    let (dir, config) = fixture(json!({"stall":"never"}));
    let cancel = AtomicBool::new(false);
    let mut runtime =
        copilot::Runtime::start(Path::new(&config.base_url), &config.api_key, &cancel).unwrap();
    let start = Instant::now();
    assert!(
        runtime
            .request_timeout("never", json!({}), &cancel, Duration::from_millis(80))
            .unwrap_err()
            .to_string()
            .contains("timed out")
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    drop(runtime);
    reaped(dir.path());
    let (dir, config) = fixture(json!({"malformed":true}));
    assert!(
        copilot::status(&config, &cancel)
            .unwrap_err()
            .to_string()
            .contains("size limit")
    );
    reaped(dir.path());
    let (dir, config) = fixture(json!({"rpc_error":true}));
    let error = copilot::status(&config, &cancel).unwrap_err().to_string();
    assert!(error.contains("[redacted]"));
    assert!(!error.contains(&config.api_key));
    reaped(dir.path());
}

#[test]
fn cli_candidate_order_matches_source_linux_and_custom_path_wins() {
    let env = BTreeMap::from([
        ("PATH".into(), "/one:/two".into()),
        ("COPILOT_CLI_PATH".into(), "/override".into()),
    ]);
    assert_eq!(
        copilot::candidates(" /custom ", &env, "linux", Path::new("/owned")),
        [
            "/custom",
            "/override",
            "/one/copilot",
            "/two/copilot",
            "/usr/local/bin/copilot",
            "/usr/bin/copilot",
            "/owned/.local/bin/copilot",
            "/owned/.npm-global/bin/copilot"
        ]
        .map(std::path::PathBuf::from)
    );
}

#[test]
fn original_javascript_model_mapping_matches_native_catalogue() {
    let dir = Fixture::new();
    let mut cases = vec![
        json!({}),
        json!({"id":"disabled","policy":{"state":"disabled"}}),
    ];
    for id in [
        "claude-fixture",
        "gpt-fixture",
        "o3-fixture",
        "codex-fixture",
        "gemini-fixture",
        "grok-fixture",
        "deepseek-fixture",
        "raptor-fixture",
        "unknown",
    ] {
        for supported in [false, true] {
            cases.push(json!({"id":id,"name":"","provider":{"id":"","name":""},"capabilities":{"limits":{"max_prompt_tokens":"64000","max_output_tokens":4000},"supports":{"reasoningEffort":supported,"vision":true}},"supportedReasoningEfforts":["weird","high","medium","none","high",false,""],"defaultReasoningEffort":"absent"}));
        }
    }
    cases.push(json!({"id":"vendor","provider":{"id":"","name":"Anthropic"},"capabilities":{"limits":{"max_prompt_tokens":0,"max_context_window_tokens":256000},"supports":{"reasoningEffort":true}},"supportedReasoningEfforts":["xhigh","max","strange"],"defaultReasoningEffort":"strange"}));
    let input = dir.path().join("models.json");
    fs::write(&input, serde_json::to_vec(&cases).unwrap()).unwrap();
    let script = dir.path().join("original.cjs");
    fs::write(&script,"const fs=require('node:fs');const source=require(process.argv[2]);process.stdout.write(JSON.stringify(source.described(JSON.parse(fs.readFileSync(process.argv[3],'utf8')))));\n").unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/copilot.js");
    let result = Command::new("node")
        .arg(script)
        .arg(source)
        .arg(input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        copilot::described(&cases),
        serde_json::from_slice::<Vec<Value>>(&result.stdout).unwrap()
    );
}

#[test]
fn an_unavailable_explicit_token_never_falls_back_to_a_different_cli_account() {
    let (dir, mut config) = fixture(json!({}));
    config.kind = "copilot-token".into();
    config.api_key.clear();
    let cancel = AtomicBool::new(false);
    assert!(
        copilot::status(&config, &cancel)
            .unwrap_err()
            .to_string()
            .contains("token is unavailable")
    );
    assert!(
        copilot::models(&config, &cancel)
            .unwrap_err()
            .to_string()
            .contains("token is unavailable")
    );
    assert!(
        scoria::providers::complete_with_options(
            &config,
            &[json!({"role":"user","content":"must not send"})],
            "",
            &scoria::providers::CompletionOptions::default(),
            |_| {},
            &cancel
        )
        .unwrap_err()
        .to_string()
        .contains("token is unavailable")
    );
    assert!(!dir.path().join("copilot.log.jsonl").exists());
}
