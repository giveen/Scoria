#![cfg(unix)]
#[path = "support/copilot_isolation.rs"]
mod copilot_isolation;
use scoria::{
    copilot,
    providers::{self, CompletionOptions, ProviderConfig},
};
use serde_json::{Value, json};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

struct Fixture(PathBuf, ProviderConfig);
impl Fixture {
    fn new(options: Value) -> Self {
        let dir =
            std::env::temp_dir().join(format!("scoria-copilot-stream-{}", uuid::Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("copilot");
        fs::write(&path, include_str!("support/copilot_fixture.py")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(path.with_extension("config.json"), options.to_string()).unwrap();
        Self(
            dir,
            ProviderConfig {
                id: "copilot".into(),
                base_url: path.to_string_lossy().into_owned(),
                model: "gpt-fixture".into(),
                ..Default::default()
            },
        )
    }
    fn records(&self) -> Vec<Value> {
        fs::read_to_string(self.0.join("copilot.log.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
    fn pid(&self) -> String {
        fs::read_to_string(self.0.join("copilot.pid")).unwrap()
    }
    fn dead(&self, pid: &str) {
        let until = Instant::now() + Duration::from_secs(2);
        while Path::new("/proc").join(pid).exists() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !Path::new("/proc").join(pid).exists(),
            "Owned reply process survived cleanup"
        );
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn tools() -> Vec<Value> {
    vec![
        json!({"type":"function","function":{"name":"read_file","description":"read a scoped file","parameters":{"type":"object","properties":{"path":{"type":"string"}}}}}),
    ]
}
fn options() -> CompletionOptions {
    CompletionOptions {
        copilot_session: Some(copilot::Turn::new()),
        tools: tools(),
        ..Default::default()
    }
}
fn initial() -> Vec<Value> {
    vec![json!({"role":"user","content":"Read the fixture"})]
}
fn follow(messages: &mut Vec<Value>, reply: &Value) {
    messages.push(
        json!({"role":"assistant","content":reply["content"],"tool_calls":reply["toolCalls"]}),
    );
    for call in reply["toolCalls"].as_array().unwrap() {
        messages.push(
            json!({"role":"tool","tool_call_id":call["id"],"content":"actual scoped file result"}),
        );
    }
}

#[test]
fn one_prompt_resumes_v2_and_v3_tool_results_and_preserves_stream_usage() {
    if copilot_isolation::isolated(
        "one_prompt_resumes_v2_and_v3_tool_results_and_preserves_stream_usage",
    ) {
        return;
    }
    for v2 in [false, true] {
        let fixture = Fixture::new(json!({"v2":v2,"permissions":true,"rounds":2}));
        let options = options();
        let cancel = AtomicBool::new(false);
        let mut messages = initial();
        for _ in 0..2 {
            let result = providers::complete_with_options(
                &fixture.1,
                &messages,
                "system rules",
                &options,
                |_| {},
                &cancel,
            )
            .unwrap();
            assert_eq!(result["finishReason"], "tool_calls");
            assert_eq!(result["toolCalls"][0]["function"]["name"], "read_file");
            assert_eq!(result["usage"]["total_tokens"], 3);
            follow(&mut messages, &result);
        }
        let mut deltas = String::new();
        let result = providers::complete_with_options(
            &fixture.1,
            &messages,
            "system rules",
            &options,
            |text| deltas.push_str(&text),
            &cancel,
        )
        .unwrap();
        assert_eq!(result["content"], "Completed fixture tool turn");
        assert_eq!(deltas, "Completed fixture tool turn");
        assert_eq!(result["reasoning"], "Fixture reasoning");
        assert_eq!(result["usage"]["total_tokens"], 7);
        assert_eq!(result["usage"]["cached_tokens"], 2);
        fixture.dead(&fixture.pid());
        let records = fixture.records();
        assert_eq!(
            records
                .iter()
                .filter(|record| record["method"] == "session.send")
                .count(),
            1
        );
        assert_eq!(
            records
                .iter()
                .filter(|record| record["method"] == "session.create")
                .count(),
            1
        );
        assert!(
            records
                .iter()
                .any(|record| record["id"] == "permission-unoffered_shell"
                    && record["result"]["result"]["kind"] == "denied-by-rules")
        );
        assert!(
            records
                .iter()
                .any(|record| record["id"] == "permission-read_file"
                    && record["result"]["result"]["kind"] == "approved")
        );
        assert!(records.iter().any(|record| record["id"] == "unoffered-call"
            && record["result"]["resultType"] == "failure"));
        assert!(
            records
                .iter()
                .any(
                    |record| record["result"]["textResultForLlm"] == "actual scoped file result"
                        || record["params"]["result"]["textResultForLlm"]
                            == "actual scoped file result"
                )
        );
    }
}

#[test]
fn scope_clones_keep_waiting_reply_then_last_drop_reaps_without_another_call() {
    if copilot_isolation::isolated(
        "scope_clones_keep_waiting_reply_then_last_drop_reaps_without_another_call",
    ) {
        return;
    }
    let fixture = Fixture::new(json!({"v2":true}));
    let options = options();
    let cancel = AtomicBool::new(false);
    let result =
        providers::complete_with_options(&fixture.1, &initial(), "", &options, |_| {}, &cancel)
            .unwrap();
    assert_eq!(result["finishReason"], "tool_calls");
    let pid = fixture.pid();
    let clone = options.clone();
    drop(options);
    assert!(Path::new("/proc").join(&pid).exists());
    let started = Instant::now();
    drop(clone);
    assert!(started.elapsed() < Duration::from_millis(50));
    fixture.dead(&pid);
}

#[test]
fn no_tools_summary_is_disposable_uses_included_model_and_never_enters_waiting_reply() {
    if copilot_isolation::isolated(
        "no_tools_summary_is_disposable_uses_included_model_and_never_enters_waiting_reply",
    ) {
        return;
    }
    let fixture = Fixture::new(
        json!({"summary":true,"models":{"models":[{"id":"gpt-fixture","billing":{"multiplier":1}},{"id":"included-model","billing":{"multiplier":0}}]}}),
    );
    let options = options();
    let cancel = AtomicBool::new(false);
    let mut messages = initial();
    let first = providers::complete_with_options(
        &fixture.1,
        &messages,
        "standing rules",
        &options,
        |_| {},
        &cancel,
    )
    .unwrap();
    let held_pid = fixture.pid();
    follow(&mut messages, &first);
    let summary_options = CompletionOptions {
        tools: Vec::new(),
        copilot_side_job: true,
        ..options.clone()
    };
    let summary = providers::complete_with_options(
        &fixture.1,
        &[json!({"role":"user","content":"compress this"})],
        "summary",
        &summary_options,
        |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(summary["content"], "Disposable summary");
    assert!(Path::new("/proc").join(&held_pid).exists());
    let result = providers::complete_with_options(
        &fixture.1,
        &messages,
        "standing rules",
        &options,
        |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(result["content"], "Completed fixture tool turn");
    fixture.dead(&held_pid);
    let records = fixture.records();
    let creates: Vec<_> = records
        .iter()
        .filter(|record| record["method"] == "session.create")
        .collect();
    assert_eq!(creates.len(), 2);
    assert_eq!(creates[0]["params"]["model"], "gpt-fixture");
    assert_eq!(creates[1]["params"]["model"], "included-model");
    assert_eq!(
        records
            .iter()
            .filter(|record| record["method"] == "session.send")
            .count(),
        2
    );
}

#[test]
fn changed_system_or_model_restarts_from_saved_history_instead_of_delivering_wrong_results() {
    if copilot_isolation::isolated(
        "changed_system_or_model_restarts_from_saved_history_instead_of_delivering_wrong_results",
    ) {
        return;
    }
    for change_model in [false, true] {
        let mut fixture = Fixture::new(json!({}));
        let options = options();
        let cancel = AtomicBool::new(false);
        let mut messages = initial();
        let first = providers::complete_with_options(
            &fixture.1,
            &messages,
            "first rules",
            &options,
            |_| {},
            &cancel,
        )
        .unwrap();
        let old_pid = fixture.pid();
        follow(&mut messages, &first);
        if change_model {
            fixture.1.model = "second-model".into();
        }
        let second = providers::complete_with_options(
            &fixture.1,
            &messages,
            if change_model {
                "first rules"
            } else {
                "changed rules"
            },
            &options,
            |_| {},
            &cancel,
        )
        .unwrap();
        assert_eq!(second["finishReason"], "tool_calls");
        fixture.dead(&old_pid);
        let records = fixture.records();
        let prompts: Vec<_> = records
            .iter()
            .filter(|record| record["method"] == "session.create")
            .collect();
        assert_eq!(prompts.len(), 2);
        assert!(
            prompts[1]["params"]["systemMessage"]["content"]
                .as_str()
                .unwrap()
                .contains("Starting fixture tool")
        );
        drop(options);
        fixture.dead(&fixture.pid());
    }
}

#[test]
fn concurrent_reply_scopes_are_independent_and_cancelling_one_does_not_kill_the_other() {
    if copilot_isolation::isolated(
        "concurrent_reply_scopes_are_independent_and_cancelling_one_does_not_kill_the_other",
    ) {
        return;
    }
    let fixture = Fixture::new(json!({}));
    let first = options();
    let second = options();
    let cancel = AtomicBool::new(false);
    let one =
        providers::complete_with_options(&fixture.1, &initial(), "one", &first, |_| {}, &cancel)
            .unwrap();
    let one_pid = fixture.pid();
    let two =
        providers::complete_with_options(&fixture.1, &initial(), "two", &second, |_| {}, &cancel)
            .unwrap();
    let two_pid = fixture.pid();
    assert_ne!(one_pid, two_pid);
    drop(first);
    fixture.dead(&one_pid);
    assert!(Path::new("/proc").join(&two_pid).exists());
    let mut messages = initial();
    follow(&mut messages, &two);
    assert_eq!(
        providers::complete_with_options(&fixture.1, &messages, "two", &second, |_| {}, &cancel)
            .unwrap()["finishReason"],
        "stop"
    );
    fixture.dead(&two_pid);
    assert_eq!(one["toolCalls"].as_array().unwrap().len(), 1);
}

#[test]
fn cancellation_during_stream_or_blocked_stdin_and_early_tool_completion_stop_and_reap() {
    if copilot_isolation::isolated(
        "cancellation_during_stream_or_blocked_stdin_and_early_tool_completion_stop_and_reap",
    ) {
        return;
    }
    for mode in [
        json!({"stream_stall":true}),
        json!({"stop_read_after_create":true}),
    ] {
        let fixture = Fixture::new(mode);
        let options = options();
        let config = fixture.1.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let task = std::thread::spawn(move || {
            providers::complete_with_options(
                &config,
                &[json!({"role":"user","content":"x".repeat(2*1024*1024)})],
                "",
                &options,
                |_| {},
                &flag,
            )
        });
        let until = Instant::now() + Duration::from_secs(5);
        while !fs::read_to_string(fixture.0.join("copilot.log.jsonl"))
            .unwrap_or_default()
            .contains("session.create")
            && Instant::now() < until
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        cancel.store(true, Ordering::Release);
        assert!(
            task.join()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        fixture.dead(&fixture.pid());
    }
    let fixture = Fixture::new(json!({"early_complete":true}));
    let options = options();
    assert!(
        providers::complete_with_options(
            &fixture.1,
            &initial(),
            "",
            &options,
            |_| {},
            &AtomicBool::new(false)
        )
        .unwrap_err()
        .to_string()
        .contains("before its result")
    );
    fixture.dead(&fixture.pid());
}

#[test]
fn prompt_conversion_matches_the_actual_original_javascript() {
    let fixture = Fixture::new(json!({}));
    let cases = vec![
        json!([]),
        json!([{"role":"system","content":"rules"},{"role":"user","content":"question"}]),
        json!([{"role":"user","content":[{"type":"text","text":"Earlier"},{"type":"image_url","image_url":{"url":"data:image/png;base64,ZWQ="}}]},{"role":"assistant","content":"Working","tool_calls":[{"id":"call-a","function":{"name":"read_file","arguments":"{}"}}]},{"role":"tool","tool_call_id":"call-a","content":"read result"}]),
        json!([{"role":"system","content":[{"type":"text","text":"Instructions"}]},{"role":"user","content":"one"},{"role":"assistant","content":"answer"},{"role":"user","content":[{"type":"text","text":"Describe"},{"type":"image_url","image_url":{"url":"data:image/png;base64,ZWQ="}},{"type":"image_url","image_url":{"url":"https://example.invalid/not-loaded.png"}}]},{"role":"user","content":"and compare"}]),
    ];
    let script = fixture.0.join("original.cjs");
    fs::write(&script,"const fs=require('node:fs'),source=require(process.argv[2]);const cases=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));process.stdout.write(JSON.stringify(cases.flatMap(messages=>[source.formatMessages(messages,true),source.formatMessages(messages,false)])));\n").unwrap();
    let input = fixture.0.join("prompts.json");
    fs::write(&input, json!(cases).to_string()).unwrap();
    let output = Command::new("node")
        .arg(script)
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../desktop/copilot.js"))
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let actual: Vec<_> = cases
        .iter()
        .flat_map(|messages| {
            [
                copilot::format_messages(messages.as_array().unwrap(), true),
                copilot::format_messages(messages.as_array().unwrap(), false),
            ]
        })
        .collect();
    assert_eq!(actual, expected);
}

fn agent_scope(fixture: &Fixture) -> scoria::agent::AgentContext {
    let cwd = fixture.0.join("workspace");
    fs::create_dir_all(&cwd).unwrap();
    scoria::agent::AgentContext {
        project: false,
        cwd,
        private_root: fixture.0.join("private-profile"),
        permission_mode: scoria::permissions::ModeHandle::default(),
        permission_grants: None,
        mcp: Default::default(),
        skills: None,
        routines: None,
        helpers: None,
        plans: None,
        questions: None,
        quiet: false,
        rules: None,
        compaction: None,
    }
}
#[test]
fn native_agent_approval_and_denial_are_real_scoped_tool_results_in_one_cli_prompt() {
    if copilot_isolation::isolated(
        "native_agent_approval_and_denial_are_real_scoped_tool_results_in_one_cli_prompt",
    ) {
        return;
    }
    for allow in [false, true] {
        let fixture = Fixture::new(
            json!({"v2":true,"tool_name":"write_file","tool_arguments":{"path":"approved.txt","content":"native approved bytes"}}),
        );
        let scope = agent_scope(&fixture);
        let options = options();
        let mut checkpoints = Vec::new();
        let mut approvals = 0;
        let result = scoria::agent::run_with_options(
            &fixture.1,
            &initial(),
            "",
            &scope,
            &options,
            |event| match event {
                scoria::agent::AgentEvent::Approval { name, reply, .. } => {
                    assert_eq!(name, "write_file");
                    approvals += 1;
                    reply.send(allow).unwrap();
                }
                scoria::agent::AgentEvent::Checkpoint(messages) => checkpoints.push(messages),
                _ => {}
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(approvals, 1);
        assert_eq!(result["content"], "Completed fixture tool turn");
        assert_eq!(scope.cwd.join("approved.txt").exists(), allow);
        if allow {
            assert_eq!(
                fs::read_to_string(scope.cwd.join("approved.txt")).unwrap(),
                "native approved bytes"
            );
        }
        let tool = result["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "tool")
            .unwrap();
        let output: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
        if allow {
            assert_eq!(output["created"], true);
        } else {
            assert!(output["error"].as_str().unwrap().contains("declined"));
        }
        assert!(
            checkpoints
                .iter()
                .any(|messages| messages.iter().any(|m| m["role"] == "tool"))
        );
        assert_eq!(
            fixture
                .records()
                .iter()
                .filter(|r| r["method"] == "session.send")
                .count(),
            1
        );
        fixture.dead(&fixture.pid());
    }
}
#[test]
fn cancelled_agent_approval_never_writes_and_scope_end_releases_waiting_cli() {
    if copilot_isolation::isolated(
        "cancelled_agent_approval_never_writes_and_scope_end_releases_waiting_cli",
    ) {
        return;
    }
    let fixture = Fixture::new(
        json!({"tool_name":"write_file","tool_arguments":{"path":"cancelled.txt","content":"must not write"}}),
    );
    let scope = agent_scope(&fixture);
    let options = options();
    let cancel = AtomicBool::new(false);
    let mut checkpoint = false;
    let result = scoria::agent::run_with_options(
        &fixture.1,
        &initial(),
        "",
        &scope,
        &options,
        |event| match event {
            scoria::agent::AgentEvent::Approval { .. } => cancel.store(true, Ordering::Release),
            scoria::agent::AgentEvent::Checkpoint(_) => checkpoint = true,
            _ => {}
        },
        &cancel,
    );
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert!(checkpoint);
    assert!(!scope.cwd.join("cancelled.txt").exists());
    let pid = fixture.pid();
    drop(options);
    fixture.dead(&pid);
}
#[test]
fn in_loop_compaction_keeps_completed_tool_ledger_and_starts_fresh_after_disposable_summary() {
    if copilot_isolation::isolated(
        "in_loop_compaction_keeps_completed_tool_ledger_and_starts_fresh_after_disposable_summary",
    ) {
        return;
    }
    let fixture = Fixture::new(
        json!({"summary":true,"finish_after_summary":true,"models":{"models":[{"id":"gpt-fixture","billing":{"multiplier":1}},{"id":"included-model","billing":{"multiplier":0}}]}}),
    );
    let mut scope = agent_scope(&fixture);
    let original = "long original fixture contents ".repeat(2500);
    fs::write(scope.cwd.join("fixture.txt"), &original).unwrap();
    let messages = initial();
    scope.compaction = Some(scoria::agent::CompactionPolicy {
        originals: Arc::new(messages.clone()),
        user_context: None,
        limit: 1000,
        window: 8000,
        output: 1800,
        level: 1,
    });
    let options = options();
    let result = scoria::agent::run_with_options(
        &fixture.1,
        &messages,
        "standing instructions",
        &scope,
        &options,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result["content"], "Completed after compacted context");
    let saved = result["messages"].as_array().unwrap();
    let tool = saved.iter().find(|m| m["role"] == "tool").unwrap();
    let output: Value = serde_json::from_str(tool["content"].as_str().unwrap()).unwrap();
    assert_eq!(
        output["text"],
        original.chars().take(40_000).collect::<String>()
    );
    assert_eq!(output["cut"], true);
    assert!(
        saved
            .iter()
            .any(|m| m["role"] == "compact" && m["resume"] == true)
    );
    assert_eq!(
        fs::read_to_string(scope.cwd.join("fixture.txt")).unwrap(),
        original
    );
    let records = fixture.records();
    let creates: Vec<_> = records
        .iter()
        .filter(|r| r["method"] == "session.create")
        .collect();
    assert!(creates.len() >= 3);
    assert!(
        creates
            .iter()
            .any(|r| r["params"]["model"] == "included-model")
    );
    assert_eq!(
        creates
            .iter()
            .filter(|r| r["params"]["availableTools"]
                .as_array()
                .is_some_and(|tools| !tools.is_empty()))
            .count(),
        2
    );
}

#[test]
fn failed_disposable_summary_keeps_approved_effect_and_checkpoint_without_another_chat_prompt() {
    if copilot_isolation::isolated(
        "failed_disposable_summary_keeps_approved_effect_and_checkpoint_without_another_chat_prompt",
    ) {
        return;
    }
    let fixture = Fixture::new(
        json!({"empty_summary":true,"tool_name":"write_file","tool_arguments":{"path":"kept.txt","content":"approved before compaction"}}),
    );
    let mut scope = agent_scope(&fixture);
    let initial = initial();
    scope.compaction = Some(scoria::agent::CompactionPolicy {
        originals: Arc::new(initial.clone()),
        user_context: None,
        limit: 1,
        window: 8000,
        output: 1800,
        level: 1,
    });
    let options = options();
    let mut approvals = 0;
    let mut saved = Vec::new();
    let mut waiting_pid = String::new();
    let result = scoria::agent::run_with_options(
        &fixture.1,
        &initial,
        "",
        &scope,
        &options,
        |event| match event {
            scoria::agent::AgentEvent::Approval { reply, .. } => {
                approvals += 1;
                reply.send(true).unwrap();
            }
            scoria::agent::AgentEvent::Checkpoint(messages) => {
                if messages.iter().any(|m| m["role"] == "tool") {
                    waiting_pid = fixture.pid();
                }
                saved = messages;
            }
            _ => {}
        },
        &AtomicBool::new(false),
    );
    assert!(result.unwrap_err().to_string().contains("empty summary"));
    assert_eq!(approvals, 1);
    assert_eq!(
        fs::read_to_string(scope.cwd.join("kept.txt")).unwrap(),
        "approved before compaction"
    );
    assert!(saved.iter().any(|m| m["role"] == "tool"));
    assert!(!saved.iter().any(|m| m["role"] == "compact"));
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|r| r["method"] == "session.send")
            .count(),
        2
    );
    drop(options);
    fixture.dead(&waiting_pid);
}

#[test]
fn application_shutdown_reaps_a_reply_waiting_for_approval() {
    const CHILD: &str = "SCORIA_COPILOT_SHUTDOWN_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "application_shutdown_reaps_a_reply_waiting_for_approval",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    let fixture = Fixture::new(json!({}));
    let options = options();
    let cancel = AtomicBool::new(false);
    providers::complete_with_options(&fixture.1, &initial(), "", &options, |_| {}, &cancel)
        .unwrap();
    let pid = fixture.pid();
    copilot::shutdown();
    fixture.dead(&pid);
    assert!(
        providers::complete_with_options(&fixture.1, &initial(), "", &options, |_| {}, &cancel)
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
}
#[test]
fn account_disconnect_cancels_owned_approval_reconnects_and_preserves_other_clis() {
    const CHILD: &str = "SCORIA_COPILOT_DISCONNECT_FIXTURE";
    if std::env::var_os(CHILD).is_none() {
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "account_disconnect_cancels_owned_approval_reconnects_and_preserves_other_clis",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        return;
    }
    // The generic runtime is deliberately not registered as Copilot: disconnect
    // must not close Antigravity or any other provider using the shared transport.
    let unrelated = Fixture::new(json!({}));
    let mut other = scoria::cli_rpc::Connection::spawn(
        Path::new(&unrelated.1.base_url),
        &["--stdio"],
        &[],
        "",
        scoria::cli_rpc::Framing::ContentLength,
        &AtomicBool::new(false),
    )
    .unwrap();
    other
        .request("connect", json!({}), &AtomicBool::new(false))
        .unwrap();
    let other_pid = unrelated.pid();
    let probe = Fixture::new(json!({"stall":"auth.getStatus"}));
    let cancelled = Arc::new(AtomicBool::new(false));
    let _scope = copilot::Turn::with_cancel(cancelled.clone());
    let worker_cancel = cancelled.clone();
    let config = probe.1.clone();
    let worker = std::thread::spawn(move || copilot::status(&config, &worker_cancel));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !probe.0.join("copilot.pid").exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(probe.0.join("copilot.pid").exists());
    copilot::disconnect();
    assert!(cancelled.load(Ordering::Acquire));
    assert!(worker.join().unwrap().is_err());
    probe.dead(&probe.pid());
    assert!(Path::new("/proc").join(&other_pid).exists());
    let fixture = Fixture::new(
        json!({"v2":true,"tool_name":"write_file","tool_arguments":{"path":"disconnected.txt","content":"must not write"}}),
    );
    let scope = agent_scope(&fixture);
    let cancelled = Arc::new(AtomicBool::new(false));
    let options = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(cancelled.clone())),
        ..options()
    };
    let mut approvals = 0;
    let result = scoria::agent::run_with_options(
        &fixture.1,
        &initial(),
        "",
        &scope,
        &options,
        |event| {
            if let scoria::agent::AgentEvent::Approval { reply, .. } = event {
                approvals += 1;
                copilot::disconnect();
                let _ = reply.send(true);
            }
        },
        &cancelled,
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .to_lowercase()
            .contains("cancel")
    );
    assert_eq!(approvals, 1);
    assert!(!scope.cwd.join("disconnected.txt").exists());
    fixture.dead(&fixture.pid());
    let before = fixture.records().len();
    let error = providers::complete_with_options(
        &fixture.1,
        &initial(),
        "",
        &options,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(error.to_string().contains("disconnected"));
    assert_eq!(
        before,
        fixture.records().len(),
        "An old turn replayed after reconnect"
    );
    assert_eq!(
        copilot::status(&fixture.1, &AtomicBool::new(false)).unwrap()["connected"],
        true
    );
    assert!(
        !copilot::models(&fixture.1, &AtomicBool::new(false))
            .unwrap()
            .is_empty()
    );
    let next = CompletionOptions {
        copilot_session: Some(copilot::Turn::new()),
        tools: tools(),
        ..Default::default()
    };
    let reply = providers::complete_with_options(
        &fixture.1,
        &initial(),
        "",
        &next,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(reply["finishReason"], "tool_calls");
    let pid = fixture.pid();
    drop(next);
    fixture.dead(&pid);
    assert!(Path::new("/proc").join(&other_pid).exists());
    drop(other);
    unrelated.dead(&other_pid);
}

#[test]
fn matching_auth_refresh_preserves_pending_reply_but_changed_key_or_path_revokes_it() {
    if copilot_isolation::isolated(
        "matching_auth_refresh_preserves_pending_reply_but_changed_key_or_path_revokes_it",
    ) {
        return;
    }
    let fixture = Fixture::new(json!({}));
    let cancelled = Arc::new(AtomicBool::new(false));
    let options = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(cancelled.clone())),
        ..options()
    };
    let reply =
        providers::complete_with_options(&fixture.1, &initial(), "", &options, |_| {}, &cancelled)
            .unwrap();
    assert_eq!(reply["finishReason"], "tool_calls");
    let first_pid = fixture.pid();
    copilot::status(&fixture.1, &AtomicBool::new(false)).unwrap();
    copilot::models(&fixture.1, &AtomicBool::new(false)).unwrap();
    assert!(
        !cancelled.load(Ordering::Acquire),
        "Same-fingerprint metadata revoked a live approval"
    );
    assert!(Path::new("/proc").join(&first_pid).exists());
    let mut changed = fixture.1.clone();
    changed.api_key = "fixture-auth-b".into();
    copilot::status(&changed, &AtomicBool::new(false)).unwrap();
    assert!(cancelled.load(Ordering::Acquire));
    fixture.dead(&first_pid);
    let before = fixture.records().len();
    assert!(
        providers::complete_with_options(
            &changed,
            &initial(),
            "",
            &options,
            |_| {},
            &AtomicBool::new(false)
        )
        .unwrap_err()
        .to_string()
        .contains("disconnected")
    );
    assert_eq!(
        fixture.records().len(),
        before,
        "An old owner replayed a request"
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    let next = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(cancelled.clone())),
        ..self::options()
    };
    providers::complete_with_options(&changed, &initial(), "", &next, |_| {}, &cancelled).unwrap();
    let second_pid = fixture.pid();
    let mut other = Fixture::new(json!({}));
    other.1.api_key = changed.api_key;
    copilot::status(&other.1, &AtomicBool::new(false)).unwrap();
    assert!(cancelled.load(Ordering::Acquire));
    fixture.dead(&second_pid);
}

#[test]
fn fresh_auth_turn_adopts_its_own_transition_and_bound_turn_never_replays_effects() {
    if copilot_isolation::isolated(
        "fresh_auth_turn_adopts_its_own_transition_and_bound_turn_never_replays_effects",
    ) {
        return;
    }
    let fixture = Fixture::new(json!({}));
    let first_cancel = Arc::new(AtomicBool::new(false));
    let first = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(first_cancel.clone())),
        ..options()
    };
    providers::complete_with_options(&fixture.1, &initial(), "", &first, |_| {}, &first_cancel)
        .unwrap();
    let first_pid = fixture.pid();
    let mut changed = fixture.1.clone();
    changed.api_key = "fixture-auth-new".into();
    let fresh_cancel = Arc::new(AtomicBool::new(false));
    let fresh = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(fresh_cancel.clone())),
        ..options()
    };
    // The first send can precede the card's400ms model probe. It must adopt its
    // own transition once, without returning an error requiring a paid retry.
    let reply =
        providers::complete_with_options(&changed, &initial(), "", &fresh, |_| {}, &fresh_cancel)
            .unwrap();
    assert_eq!(reply["finishReason"], "tool_calls");
    assert!(first_cancel.load(Ordering::Acquire));
    fixture.dead(&first_pid);
    assert!(!fresh_cancel.load(Ordering::Acquire));
    let next_pid = fixture.pid();
    let before = fixture
        .records()
        .iter()
        .filter(|event| event["args"].is_array())
        .count();
    changed.api_key = "fixture-auth-later".into();
    let error =
        providers::complete_with_options(&changed, &initial(), "", &fresh, |_| {}, &fresh_cancel)
            .unwrap_err();
    assert!(error.to_string().contains("credentials changed"));
    assert!(fresh_cancel.load(Ordering::Acquire));
    fixture.dead(&next_pid);
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|event| event["args"].is_array())
            .count(),
        before,
        "A bound reply spawned a replacement or replayed a prompt"
    );
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|event| event["method"] == "session.send")
            .count(),
        2
    );
}

#[test]
fn changed_token_during_agent_approval_cannot_execute_after_allow() {
    if copilot_isolation::isolated("changed_token_during_agent_approval_cannot_execute_after_allow")
    {
        return;
    }
    let fixture = Fixture::new(
        json!({"v2":true,"tool_name":"write_file","tool_arguments":{"path":"changed-auth.txt","content":"must not write"}}),
    );
    let scope = agent_scope(&fixture);
    let cancelled = Arc::new(AtomicBool::new(false));
    let options = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(cancelled.clone())),
        ..options()
    };
    let mut changed = fixture.1.clone();
    changed.api_key = "fixture-changed-during-approval".into();
    let mut approvals = 0;
    let error = scoria::agent::run_with_options(
        &fixture.1,
        &initial(),
        "",
        &scope,
        &options,
        |event| {
            if let scoria::agent::AgentEvent::Approval { reply, .. } = event {
                approvals += 1;
                copilot::models(&changed, &AtomicBool::new(false)).unwrap();
                let _ = reply.send(true);
            }
        },
        &cancelled,
    )
    .unwrap_err();
    assert!(error.to_string().to_lowercase().contains("cancel"));
    assert_eq!(approvals, 1);
    assert!(!scope.cwd.join("changed-auth.txt").exists());
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|event| event["method"] == "session.send")
            .count(),
        1
    );
}

#[test]
fn delayed_disconnect_reap_cannot_kill_a_new_auth_generation() {
    if copilot_isolation::isolated("delayed_disconnect_reap_cannot_kill_a_new_auth_generation") {
        return;
    }
    let fixture = Fixture::new(json!({}));
    let old_cancel = Arc::new(AtomicBool::new(false));
    let old = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(old_cancel.clone())),
        ..options()
    };
    providers::complete_with_options(&fixture.1, &initial(), "", &old, |_| {}, &old_cancel)
        .unwrap();
    let stopped = copilot::prepare_disconnect();
    assert!(old_cancel.load(Ordering::Acquire));
    let mut changed = fixture.1.clone();
    changed.api_key = "fixture-reconnect-before-reap".into();
    let cancelled = Arc::new(AtomicBool::new(false));
    let fresh = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(cancelled.clone())),
        ..options()
    };
    let mut history = initial();
    let reply =
        providers::complete_with_options(&changed, &history, "", &fresh, |_| {}, &cancelled)
            .unwrap();
    let pid = fixture.pid();
    stopped.finish();
    assert!(!cancelled.load(Ordering::Acquire));
    assert!(Path::new("/proc").join(&pid).exists());
    follow(&mut history, &reply);
    let result =
        providers::complete_with_options(&changed, &history, "", &fresh, |_| {}, &cancelled)
            .unwrap();
    assert_eq!(result["content"], "Completed fixture tool turn");
    fixture.dead(&pid);
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|event| event["method"] == "session.send")
            .count(),
        2
    );
}

#[test]
fn auth_change_after_approved_effect_keeps_completed_ledger_without_prompt_retry() {
    if copilot_isolation::isolated(
        "auth_change_after_approved_effect_keeps_completed_ledger_without_prompt_retry",
    ) {
        return;
    }
    let fixture = Fixture::new(
        json!({"v2":true,"tool_name":"write_file","tool_arguments":{"path":"completed-before-change.txt","content":"completed once"}}),
    );
    let scope = agent_scope(&fixture);
    let cancelled = Arc::new(AtomicBool::new(false));
    let options = CompletionOptions {
        copilot_session: Some(copilot::Turn::with_cancel(cancelled.clone())),
        ..options()
    };
    let mut changed = fixture.1.clone();
    changed.api_key = "fixture-after-completed-effect".into();
    let mut completed = Vec::new();
    let result = scoria::agent::run_with_options(
        &fixture.1,
        &initial(),
        "",
        &scope,
        &options,
        |event| match event {
            scoria::agent::AgentEvent::Approval { reply, .. } => {
                let _ = reply.send(true);
            }
            scoria::agent::AgentEvent::Checkpoint(history)
                if history.iter().any(|message| message["role"] == "tool") =>
            {
                if completed.is_empty() {
                    copilot::models(&changed, &AtomicBool::new(false)).unwrap();
                }
                completed = history;
            }
            _ => {}
        },
        &cancelled,
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .to_lowercase()
            .contains("cancel")
    );
    assert_eq!(
        fs::read_to_string(scope.cwd.join("completed-before-change.txt")).unwrap(),
        "completed once"
    );
    assert_eq!(
        completed
            .iter()
            .filter(|message| message["role"] == "tool")
            .count(),
        1
    );
    assert_eq!(
        fixture
            .records()
            .iter()
            .filter(|event| event["method"] == "session.send")
            .count(),
        1
    );
}
