#![cfg(unix)]
use scoria::{
    antigravity::{self, SessionContext},
    providers::{self, CompletionOptions, ProviderConfig},
};
use serde_json::{Value, json};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
// ACP has one application-global official CLI, so fixtures serialize their replacement.
static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn login_reuses_actual_source_status_tier_bounds_and_shapes() {
    let _serial = SERIAL.lock().unwrap();
    let tiers = vec![
        Value::Null,
        json!({"name":"Owned tier","id":"owned","upgradeUri":"https://example.invalid/upgrade"}),
        json!({"name":"🦆".repeat(35),"id":"x".repeat(75),"upgradeUri":12}),
        json!({"name":2.0,"id":false}),
        json!({"name":"","id":"ignored"}),
    ];
    let file =
        std::env::temp_dir().join(format!("scoria-agy-status-{}.json", uuid::Uuid::new_v4()));
    fs::write(&file, serde_json::to_vec(&tiers).unwrap()).unwrap();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../desktop/antigravity.js");
    let output = std::process::Command::new("node")
        .arg("tests/support/antigravity_status.cjs")
        .arg(source)
        .arg(&file)
        .output()
        .unwrap();
    fs::remove_file(file).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let fixture = Fixture::new(json!({}));
    let cancel = AtomicBool::new(false);
    for (tier, want) in tiers.iter().zip(expected) {
        fs::write(
            fixture.0.join("agy.config.json"),
            json!({"tier":tier}).to_string(),
        )
        .unwrap();
        let project = |value: Value| {
            let mut out = json!({"tier":value["tier"],"connected":value["connected"],"installed":value["installed"]});
            if let Some(authenticated) = value.get("authenticated") {
                out["authenticated"] = authenticated.clone();
            }
            out
        };
        assert_eq!(
            project(antigravity::status(&fixture.1, &cancel).unwrap()),
            want["status"],
            "{tier}"
        );
        assert_eq!(
            project(
                antigravity::login(&fixture.1, "gemini-api-key", "owned-key", &cancel).unwrap()
            ),
            want["login"],
            "{tier}"
        );
    }
    assert!(
        fixture
            .records()
            .iter()
            .filter(|row| row["method"] == "authenticate")
            .all(|row| row["params"]
                == json!({"methodId":"gemini-api-key","_meta":{"apiKey":"owned-key"}}))
    );
}
struct Fixture(PathBuf, ProviderConfig);
impl Fixture {
    fn new(options: Value) -> Self {
        antigravity::stop();
        let dir = std::env::temp_dir().join(format!("scoria-agy-{}", uuid::Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let cli = dir.join("agy");
        fs::write(&cli, include_str!("support/antigravity_fixture.py")).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(cli.with_extension("config.json"), options.to_string()).unwrap();
        Self(
            dir,
            ProviderConfig {
                id: "antigravity".into(),
                base_url: cli.to_string_lossy().into_owned(),
                model: "fixture-model".into(),
                ..Default::default()
            },
        )
    }
    fn options(&self) -> CompletionOptions {
        CompletionOptions {
            antigravity_context: Some(SessionContext {
                key: uuid::Uuid::new_v4().to_string(),
                cwd: self.0.clone(),
                mode: "ask".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    fn records(&self) -> Vec<Value> {
        fs::read_to_string(self.0.join("agy.log.jsonl"))
            .unwrap_or_default()
            .lines()
            .map(|s| serde_json::from_str(s).unwrap())
            .collect()
    }
    fn complete(&self, messages: &[Value], options: &CompletionOptions) -> Value {
        providers::complete_with_options(
            &self.1,
            messages,
            "Fixture system",
            options,
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        antigravity::stop();
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn initial() -> Vec<Value> {
    vec![json!({"role":"user","content":"First"})]
}
fn next(messages: &mut Vec<Value>, reply: &Value) {
    messages.push(json!({"role":"assistant","content":reply["content"]}));
    messages.push(json!({"role":"user","content":"Second"}));
}

#[test]
fn probe_login_models_usage_and_redacted_authentication() {
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({}));
    let cancel = AtomicBool::new(false);
    assert_eq!(
        antigravity::status(&fixture.1, &cancel).unwrap()["connected"],
        true
    );
    assert_eq!(
        antigravity::models(&fixture.1, &cancel).unwrap()[0]["context"],
        12345
    );
    assert_eq!(
        antigravity::account(&fixture.1, &cancel).unwrap().unwrap()["limits"][0]["remaining"],
        75
    );
    assert_eq!(
        antigravity::login(&fixture.1, "gemini-api-key", "fixture-secret", &cancel).unwrap()["authenticated"],
        true
    );
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|r| r.get("spawn").is_some_and(|v| v == &json!(["acp"])))
            .count(),
        1
    );
    drop(fixture);
    let fixture = Fixture::new(json!({"authError":true}));
    let answer =
        antigravity::login(&fixture.1, "gemini-api-key", "fixture-secret", &cancel).unwrap();
    assert_eq!(answer["connected"], false);
    assert!(!answer.to_string().contains("fixture-secret"));
}
#[test]
fn stream_retains_exact_tail_resumes_and_invalidates_changed_history() {
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({}));
    let mut options = fixture.options();
    let mut messages = initial();
    let first = fixture.complete(&messages, &options);
    assert_eq!(first["content"], "Fixture reply");
    assert_eq!(first["reasoning"], "Thinking");
    assert_eq!(first["contextUsed"], 321);
    assert_eq!(first["toolCalls"], json!([]));
    next(&mut messages, &first);
    let second = fixture.complete(&messages, &options);
    assert_eq!(second["agySessionId"], first["agySessionId"]);
    let records = fixture.records();
    assert_eq!(
        records
            .iter()
            .filter(|r| r["method"] == "session/new")
            .count(),
        1
    );
    let prompts = records
        .iter()
        .filter(|r| r["method"] == "session/prompt")
        .collect::<Vec<_>>();
    assert!(!prompts[1]["params"]["prompt"].to_string().contains("First"));
    antigravity::stop();
    options.antigravity_context.as_mut().unwrap().saved = second.clone();
    next(&mut messages, &second);
    fixture.complete(&messages, &options);
    assert!(
        fixture
            .records()
            .iter()
            .any(|r| r["method"] == "session/resume")
    );
    messages[0]["content"] = json!("Edited first");
    fixture.complete(&messages, &options);
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|r| r["method"] == "session/new")
            .count(),
        2
    );
}
#[test]
fn harness_permissions_are_bounded_and_unknown_client_capabilities_denied() {
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({"permission":true}));
    fixture.complete(&initial(), &fixture.options());
    let until = Instant::now() + Duration::from_secs(1);
    loop {
        let records = fixture.records();
        if records.iter().any(|r| {
            r["id"]
                .as_str()
                .is_some_and(|id| id.starts_with("unknown-"))
                && r["error"]["code"] == -32601
        }) {
            assert!(
                records
                    .iter()
                    .any(|r| r["result"]["outcome"]["optionId"] == "once")
            );
            assert!(records.iter().any(|r| {
                r["id"].as_str().is_some_and(|id| id.starts_with("orphan-"))
                    && r["result"]["outcome"]["outcome"] == "cancelled"
            }));
            break;
        }
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
}
#[test]
fn failed_prompt_never_retries_and_cancellation_closes_session() {
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({"promptError":true}));
    let result = providers::complete_with_options(
        &fixture.1,
        &initial(),
        "",
        &fixture.options(),
        |_| {},
        &AtomicBool::new(false),
    );
    assert!(result.is_err());
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|r| r["method"] == "session/prompt")
            .count(),
        1
    );
    assert!(
        fixture
            .records()
            .iter()
            .any(|r| r["method"] == "session/close"),
        "result={result:?} records={:?}",
        fixture.records()
    );
    drop(fixture);
    let fixture = Fixture::new(json!({"stalled":true}));
    let config = fixture.1.clone();
    let options = fixture.options();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let job = std::thread::spawn(move || {
        providers::complete_with_options(&config, &initial(), "", &options, |_| {}, &flag)
    });
    let until = Instant::now() + Duration::from_secs(2);
    while !fixture
        .records()
        .iter()
        .any(|r| r["method"] == "session/prompt")
    {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    cancel.store(true, Ordering::Release);
    assert!(job.join().unwrap().is_err());
    assert!(
        fixture
            .records()
            .iter()
            .any(|r| r["method"] == "session/cancel")
    );
    assert!(
        fixture
            .records()
            .iter()
            .any(|r| r["method"] == "session/close")
    );
}
#[test]
fn concurrent_chats_share_one_cli_and_side_jobs_do_not_spawn() {
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({}));
    let side = CompletionOptions {
        copilot_side_job: true,
        ..Default::default()
    };
    assert_eq!(fixture.complete(&initial(), &side)["content"], "");
    assert!(!fixture.0.join("agy.log.jsonl").exists());
    let jobs = (0..4)
        .map(|_| {
            let config = fixture.1.clone();
            let options = fixture.options();
            std::thread::spawn(move || {
                providers::complete_with_options(
                    &config,
                    &initial(),
                    "",
                    &options,
                    |_| {},
                    &AtomicBool::new(false),
                )
                .unwrap()
            })
        })
        .collect::<Vec<_>>();
    for job in jobs {
        assert_eq!(job.join().unwrap()["content"], "Fixture reply");
    }
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|r| r.get("spawn").is_some())
            .count(),
        1
    );
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|r| r["method"] == "session/prompt")
            .count(),
        4
    );
}

#[test]
fn temporary_sessions_close_and_resume_refusal_is_safe_only_before_prompt() {
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({"resumeRefused":true}));
    let mut options = fixture.options();
    options.antigravity_context.as_mut().unwrap().saved = json!({"agySessionId":"saved","agyCount":1,"agyHash":antigravity::helpers::hash_turns(&initial()),"agySystemHash":antigravity::helpers::hash_text("Fixture system")});
    let mut messages = initial();
    next(&mut messages, &json!({"content":"Prior answer"}));
    fixture.complete(&messages, &options);
    let records = fixture.records();
    assert_eq!(
        records
            .iter()
            .filter(|r| r["method"] == "session/resume")
            .count(),
        1
    );
    assert_eq!(
        records
            .iter()
            .filter(|r| r["method"] == "session/prompt")
            .count(),
        1
    );
    assert!(
        records
            .iter()
            .find(|r| r["method"] == "session/prompt")
            .unwrap()["params"]["prompt"]
            .to_string()
            .contains("First")
    );
    options.antigravity_context.as_mut().unwrap().temporary = true;
    let reply = fixture.complete(&initial(), &options);
    assert!(reply.get("agySessionId").is_none());
    assert!(
        fixture
            .records()
            .iter()
            .any(|r| r["method"] == "session/close")
    );
}

#[test]
fn mcp_filter_and_declared_capabilities_never_offer_disabled_or_untrusted_tools() {
    use scoria::mcp::McpConfig;
    let good = McpConfig {
        trusted: true,
        command: "fixture-server".into(),
        ..Default::default()
    };
    let mut disabled = good.clone();
    disabled.disabled_tools = vec!["dangerous".into()];
    let mut untrusted = good.clone();
    untrusted.trusted = false;
    let mut off = good.clone();
    off.enabled = false;
    let servers = antigravity::trusted_mcp_servers(&[good, disabled, untrusted, off]);
    assert_eq!(servers.len(), 1);
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({}));
    let mut options = fixture.options();
    options.antigravity_context.as_mut().unwrap().mcp_servers = servers;
    fixture.complete(&initial(), &options);
    let records = fixture.records();
    let init = records
        .iter()
        .find(|r| r["method"] == "initialize")
        .unwrap();
    assert_eq!(
        init["params"]["clientCapabilities"]["fs"]["readTextFile"],
        false
    );
    assert_eq!(init["params"]["clientCapabilities"]["terminal"], false);
    let new = records
        .iter()
        .find(|r| r["method"] == "session/new")
        .unwrap();
    assert_eq!(new["params"]["mcpServers"].as_array().unwrap().len(), 1);
    assert_eq!(new["params"]["mcpServers"][0]["command"], "fixture-server");
}

#[test]
fn inline_images_and_context_progress_are_kept_without_exporting_raw_tool_payloads() {
    let _serial = SERIAL.lock().unwrap();
    let fixture = Fixture::new(json!({"images":true}));
    let mut options = fixture.options();
    let events = Arc::new(Mutex::new(Vec::new()));
    let capture = events.clone();
    options.antigravity_progress = Some(antigravity::Progress(Arc::new(move |event| {
        capture.lock().unwrap().push(event)
    })));
    let result = fixture.complete(&initial(), &options);
    assert!(
        result["images"][0]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    let events = events.lock().unwrap();
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "reasoning" && e["delta"] == "Thinking")
    );
    assert!(
        events
            .iter()
            .any(|e| e["type"] == "activity" && e["tool"]["name"] == "fixture-tool")
    );
    assert!(
        events
            .iter()
            .all(|e| e.get("update").is_none() && e["type"] != "images")
    );
}

#[test]
fn more_than_four_inline_updates_preserve_the_actual_original_collector_order() {
    let _serial = SERIAL.lock().unwrap();
    let updates = json!(["b25l", "dHdv", "dGhyZWU=", "Zm91cg==", "Zml2ZQ==", "c2l4"]);
    let fixture = Fixture::new(json!({"imageUpdates":updates}));
    let result = fixture.complete(&initial(), &fixture.options());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let output = std::process::Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/antigravity_images.cjs"
        ))
        .arg(root.join("desktop/antigravity.js"))
        .arg(updates.to_string())
        .current_dir(&fixture.0)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["images"], original);
    assert_eq!(original.as_array().unwrap().len(), 6);
}
