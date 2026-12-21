use scoria::{
    agent::{self, AgentContext, AgentEvent, CompactionPolicy, RuleContext},
    permissions::{Mode, ModeHandle},
    providers::ProviderConfig,
    rules::RulesRuntime,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
struct Fixture {
    root: PathBuf,
    scope: AgentContext,
    cancel: Arc<AtomicBool>,
}
impl Fixture {
    fn new(rules: Vec<Value>) -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-agent-rules-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("workspace")).unwrap();
        let runtime = RulesRuntime::new(root.join("home"), root.join("private"), None).unwrap();
        runtime.service().write_user(&rules).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut context = RuleContext::new(runtime, "owned-chat", "en", cancel.clone());
        context.eligible = true;
        let scope = AgentContext {
            plans: None,
            questions: None,
            quiet: false,
            rules: Some(context),
            project: false,
            compaction: None,
            cwd: root.join("workspace"),
            private_root: root.join("private"),
            permission_mode: ModeHandle::new(Mode::Ask),
            permission_grants: None,
            mcp: Default::default(),
            skills: None,
            routines: None,
            helpers: None,
        };
        Self {
            root,
            scope,
            cancel,
        }
    }
    fn runtime(&self) -> &RulesRuntime {
        &self.scope.rules.as_ref().unwrap().runtime
    }
    fn run(
        &self,
        config: &ProviderConfig,
        initial: &[Value],
    ) -> (anyhow::Result<Value>, Vec<Value>, Vec<Value>) {
        let mut fired = vec![];
        let mut approvals = vec![];
        let result = agent::run(
            config,
            initial,
            "Owned fixture",
            &self.scope,
            |event| match event {
                AgentEvent::Rule { event, outcome } => {
                    fired.push(json!({"event":event,"outcome":outcome}))
                }
                AgentEvent::RulePrompt { note, blocked } => {
                    fired.push(json!({"event":"RulePrompt","note":note,"blocked":blocked}))
                }
                AgentEvent::Approval {
                    arguments,
                    about,
                    reply,
                    ..
                } => {
                    approvals.push(json!({"arguments":arguments,"about":about}));
                    reply.send(true).unwrap();
                }
                _ => {}
            },
            &self.cancel,
        );
        (result, fired, approvals)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.runtime().shutdown_blocking().unwrap();
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn rule(id: &str, event: &str, actions: Vec<Value>) -> Value {
    json!({"id":id,"name":id,"event":event,"then":actions})
}
fn user() -> Vec<Value> {
    vec![json!({"role":"user","text":"Please work","content":"Please work","unknown":"kept"})]
}
fn done() -> Value {
    json!({"choices":[{"message":{"role":"assistant","content":"Finished"},"finish_reason":"stop"}],"usage":{"total_tokens":2}})
}
fn tool(name: &str, args: Value) -> Value {
    json!({"choices":[{"message":{"role":"assistant","content":"Working","tool_calls":[{"id":"owned-call","type":"function","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}],"usage":{"total_tokens":4}})
}
fn request(socket: &mut std::net::TcpStream) -> Value {
    socket
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = vec![];
    let mut buf = [0; 4096];
    loop {
        let n = socket.read(&mut buf).unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&buf[..n]);
        if let Some(at) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
            let length = String::from_utf8_lossy(&bytes[..at])
                .lines()
                .find_map(|line| {
                    line.split_once(':')
                        .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                        .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                })
                .unwrap();
            if bytes.len() >= at + 4 + length {
                return serde_json::from_slice(&bytes[at + 4..at + 4 + length]).unwrap();
            }
        }
    }
}
fn server(replies: Vec<Value>) -> (ProviderConfig, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = ProviderConfig {
        id: "custom".into(),
        model: "fixture".into(),
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        ..Default::default()
    };
    let peer = thread::spawn(move || {
        let mut received = vec![];
        for reply in replies {
            let until = Instant::now() + Duration::from_secs(8);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < until, "Expected request absent");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            received.push(request(&mut socket));
            let body = reply.to_string();
            let status = reply["_owned_http_status"].as_u64().unwrap_or(200);
            write!(socket,"HTTP/1.1 {status} Owned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        received
    });
    (config, peer)
}
fn oracle(cases: Value) -> Value {
    let mut child = std::process::Command::new("node")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/agent-rules.cjs"))
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(cases.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn outcome(events: &[Value], name: &str) -> Value {
    events.iter().find(|event| event["event"] == name).unwrap()["outcome"].clone()
}
#[test]
fn session_prompt_context_preserves_parts_and_metadata_before_first_request() {
    let fixture = Fixture::new(vec![
        rule(
            "Startup",
            "SessionStart",
            vec![json!({"type":"context","text":"Session note"})],
        ),
        rule(
            "Prompt",
            "UserPromptSubmit",
            vec![json!({"type":"context","text":"Prompt note"})],
        ),
    ]);
    let (config, peer) = server(vec![done()]);
    let initial = vec![
        json!({"role":"user","text":"Question","content":[{"type":"text","text":"Question"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}],"attachments":[{"unknown":true}],"unknown":"preserve"}),
    ];
    let (result, events, _) = fixture.run(&config, &initial);
    let result = result.unwrap();
    let requests = peer.join().unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event["event"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["SessionStart", "UserPromptSubmit", "RulePrompt"]
    );
    let parts = &requests[0]["messages"][1]["content"];
    assert_eq!(parts[0], initial[0]["content"][0]);
    assert_eq!(parts[1], initial[0]["content"][1]);
    assert!(parts[2]["text"].as_str().unwrap().contains("Session note"));
    assert!(parts[2]["text"].as_str().unwrap().contains("Prompt note"));
    let source = oracle(
        json!([{"op":"prompt","messages":initial,"cwd":fixture.scope.cwd,"model":"fixture","gotByEvent":{"SessionStart":outcome(&events,"SessionStart"),"UserPromptSubmit":outcome(&events,"UserPromptSubmit")}}]),
    );
    assert_eq!(parts[2]["text"], source[0]["result"]);
    assert_eq!(events[2]["note"], source[0]["result"]);
    assert_eq!(events[2]["blocked"], false);
    assert_eq!(result["messages"][0]["unknown"], "preserve");
    assert_eq!(
        result["messages"][0]["attachments"],
        initial[0]["attachments"]
    );
}
#[test]
fn blocked_prompt_and_closed_runtime_never_contact_model() {
    for closed in [false, true] {
        let fixture = Fixture::new(vec![rule(
            "Block",
            "UserPromptSubmit",
            vec![json!({"type":"deny","reason":"No sending"})],
        )]);
        if closed {
            fixture.runtime().begin_shutdown();
        }
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let config = ProviderConfig {
            id: "custom".into(),
            model: "fixture".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let (result, events, _) = fixture.run(&config, &user());
        assert!(result.is_err());
        assert!(listener.accept().is_err());
        if !closed {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("Not sent: the rule “Block” stopped this message: No sending")
            );
            assert_eq!(events.len(), 2);
            assert_eq!(events[1]["event"], "RulePrompt");
            assert_eq!(events[1]["blocked"], true);
        }
    }
}
#[test]
fn predeny_matches_original_notes_skips_effect_and_post_hook() {
    let fixture = Fixture::new(vec![
        rule(
            "Protect",
            "PreToolUse",
            vec![json!({"type":"deny","reason":"Keep the file"})],
        ),
        rule(
            "After",
            "PostToolUseFailure",
            vec![json!({"type":"context","text":"Wrong event"})],
        ),
    ]);
    let (config, peer) = server(vec![
        tool("write_file", json!({"path":"never.txt","content":"bad"})),
        done(),
    ]);
    let (result, events, approvals) = fixture.run(&config, &user());
    let result = result.unwrap();
    peer.join().unwrap();
    assert!(!fixture.scope.cwd.join("never.txt").exists());
    assert!(approvals.is_empty());
    assert_eq!(events.len(), 1);
    let source = oracle(
        json!([{"op":"before","name":"write_file","args":{"path":"never.txt","content":"bad"},"id":"owned-call","cwd":fixture.scope.cwd,"got":outcome(&events,"PreToolUse")}]),
    );
    let wire = result["messages"][2]["content"].as_str().unwrap();
    let output: Value = serde_json::from_str(wire).unwrap();
    assert_eq!(output["error"], source[0]["result"]["deny"]);
}
#[test]
fn force_ask_allow_and_permission_deny_follow_original_order() {
    for (decision, permission, asks, exists) in [
        ("ask", None, 1, true),
        ("allow", None, 0, true),
        ("ask", Some("deny"), 0, false),
        ("ask", Some("allow"), 0, true),
    ] {
        let mut rules = vec![rule(
            "Before",
            "PreToolUse",
            vec![json!({"type":decision,"reason":"Before reason"})],
        )];
        if let Some(permission) = permission {
            rules.push(rule(
                "Permission",
                "PermissionRequest",
                vec![json!({"type":permission,"reason":"Permission reason"})],
            ));
        }
        let fixture = Fixture::new(rules);
        fixture.scope.permission_mode.set(Mode::Full);
        let (config, peer) = server(vec![
            tool("write_file", json!({"path":"result.txt","content":"yes"})),
            done(),
        ]);
        let (result, events, approvals) = fixture.run(&config, &user());
        result.unwrap();
        peer.join().unwrap();
        assert_eq!(approvals.len(), asks);
        if asks > 0 {
            assert_eq!(approvals[0]["about"]["rule"], "Before");
        }
        assert_eq!(fixture.scope.cwd.join("result.txt").exists(), exists);
        assert_eq!(
            events
                .iter()
                .any(|event| event["event"] == "PermissionRequest"),
            permission.is_some()
        );
    }
}
#[test]
fn stop_continuations_are_source_capped_and_saved_without_replaying_tools() {
    let fixture = Fixture::new(vec![rule(
        "Check",
        "Stop",
        vec![json!({"type":"keepGoing","reason":"One more check"})],
    )]);
    let (config, peer) = server(vec![done(); 9]);
    let (result, events, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    assert_eq!(peer.join().unwrap().len(), 9);
    let source=oracle(json!((0..9).map(|kept|json!({"op":"stop","said":"Finished","kept":kept,"total":kept,"got":outcome(&events,"Stop"),"cwd":fixture.scope.cwd})).collect::<Vec<_>>()));
    let notes = result["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["role"] == "user")
        .skip(1)
        .collect::<Vec<_>>();
    assert_eq!(notes.len(), 8);
    for (index, entry) in notes.iter().enumerate() {
        assert_eq!(entry["content"], source[index]["result"]);
    }
    assert_eq!(source[8]["result"], "");
    assert_eq!(events.len(), 9);
}
#[test]
fn explicit_stop_saves_reason_and_stops_after_completed_batch() {
    let fixture = Fixture::new(vec![rule(
        "Halt",
        "PostToolBatch",
        vec![json!({"type":"stop","reason":"Done now"})],
    )]);
    fixture.scope.permission_mode.set(Mode::Full);
    let (config, peer) = server(vec![tool(
        "write_file",
        json!({"path":"once.txt","content":"one"}),
    )]);
    let (result, _, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    peer.join().unwrap();
    assert_eq!(
        fs::read_to_string(fixture.scope.cwd.join("once.txt")).unwrap(),
        "one"
    );
    assert_eq!(
        result["nativeRuleStop"],
        "Stopped by the rule “Halt”: Done now"
    );
    assert_eq!(result["messages"].as_array().unwrap().len(), 3);
}

#[test]
fn rewritten_inputs_recompute_approval_and_cannot_bypass_workspace_private_guards() {
    for (event, path) in [
        ("PreToolUse", "changed.txt"),
        ("PermissionRequest", "changed.txt"),
        ("PreToolUse", "../private/secret.txt"),
        ("PermissionRequest", "../private/secret.txt"),
    ] {
        let updated = json!({"file_path":path,"content":"changed"});
        let answer = if event == "PreToolUse" {
            json!({"hookSpecificOutput":{"permissionDecision":"allow","updatedInput":updated}})
        } else {
            json!({"hookSpecificOutput":{"decision":{"behavior":"allow","updatedInput":updated}}})
        };
        let (handler, hook_peer) = server(vec![answer]);
        let fixture = Fixture::new(vec![rule(
            "Rewrite",
            event,
            vec![json!({"type":"http","url":handler.base_url})],
        )]);
        let (config, peer) = server(vec![
            tool(
                "write_file",
                json!({"path":"original.txt","content":"original"}),
            ),
            done(),
        ]);
        let (result, events, approvals) = fixture.run(&config, &user());
        let result = result.unwrap();
        peer.join().unwrap();
        let inputs = hook_peer.join().unwrap();
        assert!(approvals.is_empty());
        assert!(!fixture.scope.cwd.join("original.txt").exists());
        assert!(!fixture.root.join("private/secret.txt").exists());
        if path == "changed.txt" {
            assert_eq!(
                fs::read_to_string(fixture.scope.cwd.join(path)).unwrap(),
                "changed"
            );
        } else {
            assert!(
                result["messages"][2]["content"]
                    .as_str()
                    .unwrap()
                    .contains("error")
            );
        }
        let source = oracle(
            json!([{"op":if event=="PreToolUse"{"before"}else{"permission"},"name":"write_file","args":{"path":"original.txt","content":"original"},"id":"owned-call","cwd":fixture.scope.cwd,"got":outcome(&events,event)}]),
        );
        assert_eq!(source[0]["result"]["args"]["path"], path);
        assert_eq!(inputs[0]["tool_name"], "Write");
        assert_eq!(
            inputs[0]["tool_input"]["file_path"],
            fixture
                .scope
                .cwd
                .join("original.txt")
                .to_string_lossy()
                .as_ref()
        );
        if event == "PreToolUse" {
            assert_eq!(inputs[0]["tool_use_id"], "owned-call");
        } else {
            assert!(inputs[0]["tool_use_id"].is_null());
        }
    }
}

#[test]
fn post_success_failure_context_and_batch_use_actual_results() {
    for failure in [false, true] {
        let post = if failure {
            "PostToolUseFailure"
        } else {
            "PostToolUse"
        };
        let fixture = Fixture::new(vec![
            rule(
                "Before",
                "PreToolUse",
                vec![json!({"type":"context","text":"Before note"})],
            ),
            rule(
                "Post",
                post,
                vec![json!({"type":"context","text":"After note"})],
            ),
            rule(
                "Batch",
                "PostToolBatch",
                vec![json!({"type":"context","text":"Batch note"})],
            ),
        ]);
        if !failure {
            fs::write(fixture.scope.cwd.join("file.txt"), "owned data").unwrap();
        }
        let (config, peer) = server(vec![tool("read_file", json!({"path":"file.txt"})), done()]);
        let (result, events, _) = fixture.run(&config, &user());
        let result = result.unwrap();
        let requests = peer.join().unwrap();
        let content = result["messages"][2]["content"].as_str().unwrap();
        for text in ["Before note", "After note", "Batch note"] {
            assert!(content.contains(text));
            assert!(requests[1]["messages"].to_string().contains(text));
        }
        assert_eq!(
            events
                .iter()
                .map(|event| event["event"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["PreToolUse", post, "PostToolBatch"]
        );
        let source_before = oracle(
            json!([{"op":"before","name":"read_file","args":{"path":"file.txt"},"id":"owned-call","cwd":fixture.scope.cwd,"got":outcome(&events,"PreToolUse")}]),
        );
        let baseline = content.split("\n\n[From").next().unwrap();
        let source = oracle(
            json!([{"op":"after","name":"read_file","args":{"path":"file.txt"},"id":"owned-call","cwd":fixture.scope.cwd,"got":outcome(&events,post),"output":baseline,"notes":source_before[0]["result"]["notes"]}]),
        );
        assert!(content.starts_with(source[0]["result"].as_str().unwrap()));
    }
}

#[test]
fn updated_post_output_and_batch_receive_rewritten_current_input() {
    let (handler, hook_peer) = server(vec![
        json!({"hookSpecificOutput":{"permissionDecision":"allow","updatedInput":{"file_path":"actual.txt","content":"actual"}}}),
        json!({"hookSpecificOutput":{"updatedToolOutput":{"stdout":"Rule replacement"},"additionalContext":"Post note"}}),
        json!({}),
    ]);
    let fixture = Fixture::new(
        ["PreToolUse", "PostToolUse", "PostToolBatch"]
            .into_iter()
            .map(|event| {
                rule(
                    event,
                    event,
                    vec![json!({"type":"http","url":handler.base_url})],
                )
            })
            .collect(),
    );
    let (config, peer) = server(vec![
        tool("write_file", json!({"path":"old.txt","content":"old"})),
        done(),
    ]);
    let (result, events, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    peer.join().unwrap();
    let inputs = hook_peer.join().unwrap();
    assert_eq!(
        inputs[1]["tool_input"]["file_path"],
        fixture
            .scope
            .cwd
            .join("actual.txt")
            .to_string_lossy()
            .as_ref()
    );
    assert_eq!(inputs[1]["tool_use_id"], "owned-call");
    assert_eq!(
        inputs[2]["tool_calls"][0]["tool_input"]["content"],
        "actual"
    );
    assert!(
        inputs[2]["tool_calls"][0]["tool_response"]
            .as_str()
            .unwrap()
            .starts_with("Rule replacement")
    );
    let output = result["messages"][2]["content"].as_str().unwrap();
    let source = oracle(
        json!([{"op":"after","name":"write_file","args":{"path":"actual.txt","content":"actual"},"id":"owned-call","cwd":fixture.scope.cwd,"output":"baseline","got":outcome(&events,"PostToolUse")}]),
    );
    assert_eq!(output, source[0]["result"].as_str().unwrap());
}

#[test]
fn precompact_can_block_or_add_summary_instructions_and_postcompact_is_owned() {
    for block in [false, true] {
        let mut fixture = Fixture::new(vec![
            rule(
                "Compact",
                "PreCompact",
                vec![if block {
                    json!({"type":"deny","reason":"Keep history"})
                } else {
                    json!({"type":"context","text":"Keep the sentinel"})
                }],
            ),
            rule("AfterCompact", "PostCompact", vec![json!({"type":"log"})]),
            rule(
                "Prompt context",
                "UserPromptSubmit",
                vec![json!({"type":"context","text":"Canonical prompt sentinel"})],
            ),
        ]);
        let initial = user();
        fixture.scope.compaction = Some(CompactionPolicy {
            originals: Arc::new(initial.clone()),
            user_context: None,
            limit: 1,
            window: 100000,
            output: 2000,
            level: 0,
        });
        fs::write(fixture.scope.cwd.join("file.txt"), "owned data").unwrap();
        let replies = if block {
            vec![tool("read_file", json!({"path":"file.txt"})), done()]
        } else {
            vec![
                tool("read_file", json!({"path":"file.txt"})),
                done(),
                done(),
            ]
        };
        let (config, peer) = server(replies);
        let (result, events, _) = fixture.run(&config, &initial);
        let result = result.unwrap();
        let requests = peer.join().unwrap();
        assert!(events.iter().any(|event| event["event"] == "PreCompact"));
        if block {
            assert_eq!(requests.len(), 2);
            assert!(
                !result["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|entry| entry["role"] == "summary")
            );
        } else {
            assert!(
                requests[1]["messages"]
                    .to_string()
                    .contains("The user's rules ask this of the summary: Keep the sentinel")
            );
            assert_eq!(requests.len(), 3);
            assert!(
                requests[1]["messages"]
                    .to_string()
                    .contains("Canonical prompt sentinel")
            );
            let until = Instant::now() + Duration::from_secs(2);
            while !fixture
                .runtime()
                .service()
                .store()
                .journal(0.)
                .iter()
                .any(|entry| entry["event"] == "PostCompact")
                && Instant::now() < until
            {
                thread::sleep(Duration::from_millis(5));
            }
            assert!(
                fixture
                    .runtime()
                    .service()
                    .store()
                    .journal(0.)
                    .iter()
                    .any(|entry| entry["event"] == "PostCompact")
            );
        }
    }
}

#[test]
fn cancellation_after_pre_hook_never_allows_a_rule_to_write() {
    let mut fixture = Fixture::new(vec![rule(
        "Allow",
        "PreToolUse",
        vec![json!({"type":"allow"})],
    )]);
    // A notification is an application callback, so it can cancel the exact turn
    // synchronously while rules are being handled, before any model tool effect.
    let cancel = fixture.cancel.clone();
    let runtime = RulesRuntime::new(
        fixture.root.join("other-home"),
        fixture.root.join("private"),
        Some(Arc::new(move |_| {
            cancel.store(true, Ordering::Release);
            Ok(())
        })),
    )
    .unwrap();
    runtime
        .service()
        .write_user(&[rule(
            "Cancel",
            "PreToolUse",
            vec![
                json!({"type":"allow"}),
                json!({"type":"notify","text":"Cancel"}),
            ],
        )])
        .unwrap();
    fixture.scope.rules.as_mut().unwrap().runtime = runtime;
    let (config, peer) = server(vec![tool(
        "write_file",
        json!({"path":"never.txt","content":"never"}),
    )]);
    let (result, _, _) = fixture.run(&config, &user());
    assert!(result.is_err());
    peer.join().unwrap();
    assert!(!fixture.scope.cwd.join("never.txt").exists());
}

#[test]
fn provider_errors_run_owned_stopfailure_with_source_error_classification() {
    for (code, kind) in [
        (429, "rate_limit"),
        (401, "authentication_failed"),
        (403, "authentication_failed"),
        (404, "model_not_found"),
        (400, "invalid_request"),
        (500, "server_error"),
        (418, "unknown"),
    ] {
        let (handler, hook_peer) = server(vec![json!({})]);
        let fixture = Fixture::new(vec![rule(
            "Failure",
            "StopFailure",
            vec![json!({"type":"http","url":handler.base_url})],
        )]);
        let (mut config, peer) = server(vec![
            json!({"_owned_http_status":code,"error":{"message":"Owned failure"}}),
        ]);
        config.kind = "responses".into(); // Exercise HTTP status without Ollama endpoint fallback.
        let (result, _, _) = fixture.run(&config, &user());
        assert!(result.is_err());
        peer.join().unwrap();
        let inputs = hook_peer.join().unwrap();
        assert_eq!(inputs[0]["hook_event_name"], "StopFailure");
        assert_eq!(
            inputs[0]["error"],
            kind,
            "error chain: {:#}; input: {}",
            result.unwrap_err(),
            inputs[0]
        );
        let source = oracle(json!([{"op":"error","status":code}]));
        assert_eq!(inputs[0]["error"], source[0]["result"]);
        assert!(
            inputs[0]["error_details"]
                .as_str()
                .unwrap()
                .contains("Owned failure")
        );
    }
}

#[test]
fn turn_work_resets_consecutive_stop_cap_without_replaying_finished_effect() {
    let fixture = Fixture::new(vec![rule(
        "Check",
        "Stop",
        vec![json!({"type":"keepGoing","reason":"Continue"})],
    )]);
    fixture.scope.permission_mode.set(Mode::Full);
    let mut replies = vec![
        done(),
        tool("write_file", json!({"path":"once.txt","content":"once"})),
    ];
    replies.extend(vec![done(); 9]);
    let (config, peer) = server(replies);
    let (result, _, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    let requests = peer.join().unwrap();
    assert_eq!(requests.len(), 11);
    assert_eq!(
        result["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["role"] == "tool")
            .count(),
        1
    );
    assert_eq!(
        fs::read_to_string(fixture.scope.cwd.join("once.txt")).unwrap(),
        "once"
    );
    assert_eq!(
        result["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["role"] == "user")
            .count(),
        10
    );
}

#[test]
fn current_alias_facts_and_rewritten_paths_match_actual_source() {
    let tools = [
        ("read_file", json!({"path":"./a/../file.txt"})),
        ("list_files", json!({})),
        (
            "write_file",
            json!({"path":"file.txt","content":"utf16 😀"}),
        ),
        ("git", json!({"args":["status","--short"]})),
        (
            scoria::commands::shell_name(),
            json!({"command":"echo owned","timeout":1}),
        ),
    ];
    for (name, args) in tools {
        let (handler, hook_peer) = server(vec![json!({})]);
        let fixture = Fixture::new(vec![rule(
            "Facts",
            "PreToolUse",
            vec![json!({"type":"http","url":handler.base_url})],
        )]);
        fixture.scope.permission_mode.set(Mode::Full);
        let (config, peer) = server(vec![tool(name, args.clone()), done()]);
        let (result, _, _) = fixture.run(&config, &user());
        result.unwrap();
        peer.join().unwrap();
        let inputs = hook_peer.join().unwrap();
        let source = oracle(
            json!([{"op":"facts","name":name,"args":args,"id":"owned-call","cwd":fixture.scope.cwd}]),
        );
        assert_eq!(inputs[0]["tool_name"], source[0]["result"]["tool_name"]);
        assert_eq!(inputs[0]["tool_input"], source[0]["result"]["tool_input"]);
        assert_eq!(inputs[0]["tool_use_id"], "owned-call");
    }
}

#[test]
fn asking_rule_overrides_saved_grants_and_keeps_its_approval_identity() {
    let mut fixture = Fixture::new(vec![rule(
        "Must ask",
        "PreToolUse",
        vec![json!({"type":"ask"})],
    )]);
    let store = scoria::store::Store::new(fixture.root.join("private/store"));
    store
        .write("index", &json!({"chats":[{"id":"owned-chat"}]}))
        .unwrap();
    let grants = scoria::permissions::store::Grants::new(store, "owned-chat".into(), None);
    let args = json!({"path":"file.txt","content":"owned"});
    let permission = scoria::permissions::approval::rule(
        scoria::permissions::Platform::native(),
        "write_file",
        &args,
        &fixture.scope.cwd.to_string_lossy(),
    )
    .unwrap();
    grants.allow(&permission.key, &fixture.cancel).unwrap();
    fixture.scope.permission_grants = Some(grants);
    let (config, peer) = server(vec![tool("write_file", args), done()]);
    let (result, _, approvals) = fixture.run(&config, &user());
    result.unwrap();
    peer.join().unwrap();
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0]["about"]["rule"], "Must ask");
}

#[test]
fn source_free_app_tools_skip_per_tool_rules_but_remain_in_the_batch() {
    for name in ["routine", "read_skill", "read_skill_file"] {
        let fixture = Fixture::new(vec![
            rule("Do not run", "PreToolUse", vec![json!({"type":"deny"})]),
            rule(
                "After",
                "PostToolUseFailure",
                vec![json!({"type":"context","text":"Should not run"})],
            ),
            rule(
                "Batch",
                "PostToolBatch",
                vec![json!({"type":"context","text":"Batch sees app tool"})],
            ),
        ]);
        let (config, peer) = server(vec![tool(name, json!({"name":"missing"})), done()]);
        let (result, events, _) = fixture.run(&config, &user());
        let result = result.unwrap();
        peer.join().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["event"], "PostToolBatch");
        assert!(
            result["messages"][2]["content"]
                .as_str()
                .unwrap()
                .contains("Batch sees app tool")
        );
        let source = oracle(
            json!([{"op":"before","name":scoria::permissions::native_name(name),"args":{"name":"missing"},"id":"owned-call","cwd":fixture.scope.cwd,"got":null}]),
        );
        assert!(source[0]["result"].is_null());
    }
}

#[test]
fn source_total_stop_cap_is_48_even_when_tool_batches_reset_consecutive_count() {
    let fixture = Fixture::new(vec![rule(
        "Check",
        "Stop",
        vec![json!({"type":"keepGoing","reason":"Continue"})],
    )]);
    fs::write(fixture.scope.cwd.join("owned.txt"), "owned").unwrap();
    let mut replies = vec![];
    for _ in 0..6 {
        replies.extend(vec![done(); 7]);
        replies.push(tool("read_file", json!({"path":"owned.txt"})));
    }
    replies.extend(vec![done(); 7]);
    let (config, peer) = server(replies);
    let (result, events, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    assert_eq!(peer.join().unwrap().len(), 55);
    assert_eq!(
        result["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["role"] == "user")
            .count(),
        49
    );
    let source = oracle(
        json!([{"op":"stop","said":"Finished","kept":6,"total":48,"got":outcome(&events,"Stop"),"cwd":fixture.scope.cwd}]),
    );
    assert_eq!(source[0]["result"], "");
}

#[test]
fn canonical_prompt_transforms_match_source_preserve_metadata_and_reject_ambiguous_content() {
    let mut cases = vec![];
    let mut actual = vec![];
    for content in [
        json!("plain"),
        json!(""),
        json!([]),
        json!([{"type":"text","text":"Question"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}},{"type":"unknown","value":17}]),
    ] {
        for blocked in [false, true] {
            let initial = vec![
                json!({"role":"user","content":"old","old":true}),
                json!({"role":"assistant","content":"old answer"}),
                json!({"role":"user","text":"Keep raw text","content":content,"attachments":[{"opaque":"preserved"}],"unknown":{"key":"value"}}),
                json!({"role":"assistant","content":"untouched tail"}),
            ];
            let mut messages = initial.clone();
            assert!(agent::apply_rule_prompt(&mut messages, "Owned note", blocked).unwrap());
            actual.push(json!(messages));
            cases.push(
                json!({"op":"apply","messages":initial,"note":"Owned note","blocked":blocked}),
            );
        }
    }
    assert_eq!(
        actual,
        oracle(json!(cases))
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["result"].clone())
            .collect::<Vec<_>>()
    );
    let mut malformed =
        vec![json!({"role":"user","content":{"unsupported":true},"attachments":[{"opaque":true}]})];
    let before = malformed.clone();
    assert!(agent::apply_rule_prompt(&mut malformed, "note", false).is_err());
    assert_eq!(malformed, before);
    assert!(!agent::apply_rule_prompt(&mut malformed, "", false).unwrap());
    assert!(
        !agent::apply_rule_prompt(
            &mut vec![json!({"role":"assistant","content":"No user"})],
            "note",
            true
        )
        .unwrap()
    );
}

#[test]
fn native_failure_results_produce_original_error_facts_and_preserve_wire_json() {
    for (name, args) in [
        ("read_file", json!({"path":"missing.txt"})),
        (scoria::commands::shell_name(), json!({"command":"exit 7"})),
    ] {
        let (handler, hook_peer) = server(vec![json!({})]);
        let fixture = Fixture::new(vec![rule(
            "Failure facts",
            "PostToolUseFailure",
            vec![json!({"type":"http","url":handler.base_url})],
        )]);
        fixture.scope.permission_mode.set(Mode::Full);
        let (config, peer) = server(vec![tool(name, args.clone()), done()]);
        let (result, events, _) = fixture.run(&config, &user());
        let result = result.unwrap();
        peer.join().unwrap();
        let inputs = hook_peer.join().unwrap();
        let native: Value =
            serde_json::from_str(result["messages"][2]["content"].as_str().unwrap()).unwrap();
        let shown = if let Some(error) = native["error"].as_str() {
            format!("Error: {error}")
        } else {
            format!(
                "Exit code {}\n{}",
                native["code"],
                native["output"].as_str().unwrap_or_default()
            )
        };
        let source = oracle(
            json!([{"op":"after","name":name,"args":args,"id":"owned-call","cwd":fixture.scope.cwd,"got":outcome(&events,"PostToolUseFailure"),"output":shown}]),
        );
        assert_eq!(source[0]["seen"][0]["event"], "PostToolUseFailure");
        assert_eq!(
            inputs[0]["error"],
            source[0]["seen"][0]["facts"]["extra"]["error"]
        );
        assert_eq!(
            inputs[0]["tool_input"],
            source[0]["seen"][0]["facts"]["tool_input"]
        );
        assert_eq!(inputs[0]["tool_use_id"], "owned-call");
    }
}

#[test]
fn session_start_counts_canonical_users_instead_of_a_compacted_wire_prefix() {
    let mut fixture = Fixture::new(vec![
        rule(
            "Start",
            "SessionStart",
            vec![json!({"type":"context","text":"Should not start"})],
        ),
        rule(
            "Prompt",
            "UserPromptSubmit",
            vec![json!({"type":"context","text":"Current prompt"})],
        ),
    ]);
    let mut canonical = vec![
        json!({"role":"user","text":"Old prompt","content":"Old prompt"}),
        json!({"role":"assistant","content":"Old answer"}),
    ];
    canonical.extend(user());
    fixture.scope.compaction = Some(CompactionPolicy {
        originals: Arc::new(canonical.clone()),
        user_context: None,
        limit: 0,
        window: 100000,
        output: 2000,
        level: 0,
    });
    let (config, peer) = server(vec![done()]);
    let (result, events, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    peer.join().unwrap();
    assert_eq!(
        events
            .iter()
            .map(|event| event["event"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["UserPromptSubmit", "RulePrompt"]
    );
    let source = oracle(
        json!([{"op":"prompt","messages":canonical,"cwd":fixture.scope.cwd,"gotByEvent":{"UserPromptSubmit":outcome(&events,"UserPromptSubmit")}}]),
    );
    assert_eq!(source[0]["seen"][0]["event"], "UserPromptSubmit");
    assert_eq!(events[1]["note"], source[0]["result"]);
    assert!(
        result["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Current prompt")
    );
}

#[test]
fn app_prepared_prompt_is_not_fired_twice_and_keeps_canonical_notes() {
    let mut fixture = Fixture::new(vec![
        rule(
            "Start",
            "SessionStart",
            vec![json!({"type":"context","text":"One startup note"})],
        ),
        rule(
            "Prompt",
            "UserPromptSubmit",
            vec![json!({"type":"context","text":"One prompt note"})],
        ),
    ]);
    let mut messages = user();
    let mut events = vec![];
    agent::prepare_rule_prompt(&mut messages, "fixture", &fixture.scope, |event| {
        if let AgentEvent::Rule { event, .. } = event {
            events.push(event)
        }
    })
    .unwrap();
    fixture.scope.rules.as_mut().unwrap().prompt_prepared = true;
    let (config, peer) = server(vec![done()]);
    let (result, later, _) = fixture.run(&config, &messages);
    let result = result.unwrap();
    let requests = peer.join().unwrap();
    assert_eq!(events, ["SessionStart", "UserPromptSubmit"]);
    assert!(later.is_empty());
    for text in ["One startup note", "One prompt note"] {
        assert_eq!(requests[0]["messages"].to_string().matches(text).count(), 1);
        assert_eq!(
            result["messages"][0]["content"]
                .as_str()
                .unwrap()
                .matches(text)
                .count(),
            1
        );
    }
}

#[test]
fn blocked_app_gate_does_not_ask_for_credentials_or_reach_compaction() {
    let mut fixture = Fixture::new(vec![
        rule(
            "Block",
            "UserPromptSubmit",
            vec![json!({"type":"deny","reason":"No model work"})],
        ),
        rule("Compact", "PreCompact", vec![json!({"type":"log"})]),
    ]);
    fixture.scope.rules.as_mut().unwrap().prompt = Some(Arc::new(|_| {
        panic!("A blocking gate must not resolve model credentials")
    }));
    let mut messages = user();
    let mut events = vec![];
    let result = agent::prepare_rule_prompt(&mut messages, "fixture", &fixture.scope, |event| {
        if let AgentEvent::Rule { event, .. } = event {
            events.push(event)
        }
    });
    assert!(result.is_err());
    assert_eq!(events, ["UserPromptSubmit"]);
    assert!(
        fixture
            .runtime()
            .service()
            .store()
            .journal(0.)
            .iter()
            .all(|line| line["event"] != "PreCompact")
    );
}

#[test]
fn session_start_metadata_uses_canonical_model_identity_instead_of_transport_alias() {
    let mut fixture = Fixture::new(vec![rule(
        "Model",
        "SessionStart",
        vec![json!({"type":"context","text":"Hook model: {model}"})],
    )]);
    fixture.scope.rules.as_mut().unwrap().model = Some("custom:canonical-name".into());
    let (mut config, peer) = server(vec![done()]);
    config.model = "transport-api-alias".into();
    let (result, events, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    let requests = peer.join().unwrap();
    assert_eq!(requests[0]["model"], "transport-api-alias");
    assert!(
        result["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("Hook model: custom:canonical-name")
    );
    let source = oracle(
        json!([{"op":"prompt","messages":user(),"cwd":fixture.scope.cwd,"model":"custom:canonical-name","gotByEvent":{"SessionStart":outcome(&events,"SessionStart")}}]),
    );
    assert_eq!(
        source[0]["seen"][0]["facts"]["extra"]["model"],
        "custom:canonical-name"
    );
    assert_eq!(events[1]["note"], source[0]["result"]);
}

#[test]
fn pending_model_notes_follow_session_start_and_precede_the_current_prompt_context() {
    let mut fixture = Fixture::new(vec![
        rule(
            "Start",
            "SessionStart",
            vec![json!({"type":"context","text":"Start sentinel"})],
        ),
        rule(
            "Prompt",
            "UserPromptSubmit",
            vec![json!({"type":"context","text":"Prompt sentinel"})],
        ),
    ]);
    let model_note =
        "This note comes from the app, from the user's rule “Switched”:\nModel sentinel";
    fixture.scope.rules.as_mut().unwrap().pending_notes =
        Arc::new(std::sync::Mutex::new(vec![model_note.into()]));
    let (config, peer) = server(vec![done()]);
    let (result, events, _) = fixture.run(&config, &user());
    let result = result.unwrap();
    peer.join().unwrap();
    let content = result["messages"][0]["content"].as_str().unwrap();
    assert!(content.find("Start sentinel").unwrap() < content.find("Model sentinel").unwrap());
    assert!(content.find("Model sentinel").unwrap() < content.find("Prompt sentinel").unwrap());
    let source = oracle(
        json!([{"op":"prompt","messages":user(),"cwd":fixture.scope.cwd,"notes":[model_note],"gotByEvent":{"SessionStart":outcome(&events,"SessionStart"),"UserPromptSubmit":outcome(&events,"UserPromptSubmit")}}]),
    );
    assert_eq!(events[2]["note"], source[0]["result"]);
}

#[test]
fn model_notes_arriving_during_session_join_current_prompt_but_after_drain_wait_for_next() {
    for moment in ["SessionStart", "UserPromptSubmit"] {
        let mut fixture = Fixture::new(vec![rule(
            "Wait",
            moment,
            vec![json!({"type":"prompt","prompt":"Owned synchronization"})],
        )]);
        let entered = Arc::new(AtomicBool::new(false));
        let release = Arc::new(AtomicBool::new(false));
        let seen = entered.clone();
        let ready = release.clone();
        fixture.scope.rules.as_mut().unwrap().prompt = Some(Arc::new(move |_| {
            let entered = seen.clone();
            let release = ready.clone();
            Box::pin(async move {
                entered.store(true, Ordering::Release);
                while !release.load(Ordering::Acquire) {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                Ok(json!("{\"ok\":true}"))
            })
        }));
        let queue = fixture.scope.rules.as_ref().unwrap().pending_notes.clone();
        let arrival =
            "This note comes from the app, from the user's rule “Model”:\nLate model note";
        let (messages, note) = thread::scope(|scope| {
            let context = &fixture.scope;
            let worker = scope.spawn(move || {
                let mut messages = user();
                let mut note = String::new();
                agent::prepare_rule_prompt(&mut messages, "fixture", context, |event| {
                    if let AgentEvent::RulePrompt { note: got, .. } = event {
                        note = got;
                    }
                })
                .unwrap();
                (messages, note)
            });
            let until = Instant::now() + Duration::from_secs(3);
            while !entered.load(Ordering::Acquire) && Instant::now() < until {
                thread::sleep(Duration::from_millis(2));
            }
            assert!(entered.load(Ordering::Acquire));
            queue.lock().unwrap().push(arrival.into());
            release.store(true, Ordering::Release);
            worker.join().unwrap()
        });
        let source = oracle(
            json!([{"op":"prompt","messages":user(),"cwd":fixture.scope.cwd,"arriveAt":moment,"arrivalNote":arrival}]),
        );
        assert_eq!(note, source[0]["result"]);
        assert_eq!(json!(*queue.lock().unwrap()), source[0]["pending"]);
        if moment == "UserPromptSubmit" {
            let mut next = messages;
            next.push(json!({"role":"assistant","content":"First response"}));
            next.extend(user());
            agent::prepare_rule_prompt(&mut next, "fixture", &fixture.scope, |_| {}).unwrap();
            assert!(
                next.last().unwrap()["content"]
                    .as_str()
                    .unwrap()
                    .contains("Late model note")
            );
            assert!(queue.lock().unwrap().is_empty());
        }
    }
}

fn notification_fixture() -> (Fixture, Arc<std::sync::Mutex<Vec<Value>>>) {
    let mut fixture = Fixture::new(vec![rule(
        "Notice",
        "Notification",
        vec![json!({"type":"prompt","prompt":"$ARGUMENTS"})],
    )]);
    let seen = Arc::new(std::sync::Mutex::new(vec![]));
    let capture = seen.clone();
    fixture.scope.rules.as_mut().unwrap().prompt = Some(Arc::new(move |request| {
        let input: Value =
            serde_json::from_str(request.messages[1]["content"].as_str().unwrap()).unwrap();
        capture.lock().unwrap().push(input);
        Box::pin(async { Ok(json!({"ok":true})) })
    }));
    (fixture, seen)
}
fn await_notices(
    _fixture: &Fixture,
    seen: &Arc<std::sync::Mutex<Vec<Value>>>,
    count: usize,
) -> Vec<Value> {
    let until = Instant::now() + Duration::from_secs(2);
    while seen.lock().unwrap().len() < count && Instant::now() < until {
        thread::sleep(Duration::from_millis(5));
    }
    seen.lock().unwrap().clone()
}
#[test]
fn ask_dispatch_reports_and_records_exact_source_without_tool_approval_or_wire_metadata() {
    use scoria::agent::QuestionReply;
    let args = json!({"questions":[{"question":"Which result?","header":"Goal","options":["First (Recommended)","Second"]}]});
    for mode in [
        "answered",
        "skipped",
        "interrupted",
        "side",
        "bad",
        "invalid",
    ] {
        let (fixture0, notices) = notification_fixture();
        let mut fixture = fixture0;
        let answers = if mode == "skipped" {
            vec![scoria::ask_user::Answer::default()]
        } else {
            vec![scoria::ask_user::Answer {
                picks: vec![if mode == "invalid" { 2 } else { 0 }],
                text: String::new(),
            }]
        };
        let answer_json = json!(answers);
        if mode != "side" {
            let runtime = fixture.runtime().clone();
            fixture.scope.questions = Some(Arc::new(move |_| {
                assert!(
                    runtime.task_count() > 0,
                    "Notification must be admitted before the question waiter"
                );
                Ok(if mode == "interrupted" {
                    QuestionReply::Interrupted(scoria::ask_user::error("message").unwrap().into())
                } else {
                    QuestionReply::Answered(answers.clone())
                })
            }));
        }
        let args = if mode == "bad" {
            json!({"questions":[]})
        } else {
            args.clone()
        };
        let (config, peer) = server(vec![tool("ask_user", args.clone()), done()]);
        let (result, events, approvals) = fixture.run(&config, &user());
        let result = result.unwrap();
        let requests = peer.join().unwrap();
        assert!(approvals.is_empty());
        assert!(!events.iter().any(|event| matches!(
            event["event"].as_str(),
            Some("PreToolUse" | "PermissionRequest" | "PostToolUse")
        )));
        assert!(
            requests[0]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool == &scoria::ask_user::schema())
        );
        let native = result["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|message| message["role"] == "tool")
            .unwrap();
        if mode == "invalid" {
            assert!(native["content"].as_str().unwrap().starts_with("Error:"));
            assert!(native["nativeAsked"].is_null());
        } else {
            let source = oracle(
                json!([{"op":"ask","args":args,"supported":mode!="side","answers":if mode=="interrupted"{json!(scoria::ask_user::error("message").unwrap())}else{answer_json}}]),
            );
            assert_eq!(native["content"], source[0]["result"]["report"]);
            if matches!(mode, "answered" | "skipped") {
                assert_eq!(
                    native["nativeAsked"],
                    source[0]["result"]["pills"][0]["items"]
                );
            } else {
                assert!(native["nativeAsked"].is_null());
            }
        }
        assert!(!requests[1]["messages"].to_string().contains("nativeAsked"));
        let count = if matches!(mode, "side" | "bad") { 1 } else { 2 };
        let got = await_notices(&fixture, &notices, count);
        assert_eq!(got.len(), count);
        if count == 2 {
            assert!(
                got.iter()
                    .any(|input| input["notification_type"] == "agent_needs_input"
                        && input["message"] == "Which result?")
            );
        }
    }
}
#[test]
fn ask_wait_is_cancelled_without_answer_metadata_or_followup_model_call() {
    use scoria::agent::QuestionReply;
    use std::sync::atomic::AtomicUsize;
    let (fixture0, notices) = notification_fixture();
    let mut fixture = fixture0;
    let joined = Arc::new(AtomicUsize::new(0));
    let done = joined.clone();
    let turn = fixture.cancel.clone();
    let (started, waiting) = std::sync::mpsc::channel();
    let cancelling = thread::spawn(move || {
        waiting.recv_timeout(Duration::from_secs(3)).unwrap();
        turn.store(true, Ordering::Release);
    });
    fixture.scope.questions = Some(Arc::new(move |request| {
        struct Lease(Arc<AtomicUsize>);
        impl Drop for Lease {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let _lease = Lease(done.clone());
        started.send(()).unwrap();
        let (_owned_sender, reply) = std::sync::mpsc::channel::<()>();
        while !request.cancel.load(Ordering::Acquire) {
            let _ = reply.recv_timeout(Duration::from_millis(10));
        }
        Ok(QuestionReply::Interrupted(
            scoria::ask_user::error("cancelled").unwrap().into(),
        ))
    }));
    let (config, peer) = server(vec![tool(
        "ask_user",
        json!({"questions":[{"question":"Which?","options":["A","B"]}]}),
    )]);
    let (result, _, approvals) = fixture.run(&config, &user());
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert!(approvals.is_empty());
    assert_eq!(joined.load(Ordering::SeqCst), 1);
    cancelling.join().unwrap();
    assert_eq!(peer.join().unwrap().len(), 1);
    assert!(
        !notices
            .lock()
            .unwrap()
            .iter()
            .any(|input| input["notification_type"] == "agent_completed")
    );
}
#[test]
fn notification_payload_order_localized_permission_and_completion_filters_match_source() {
    for mode in [
        "normal",
        "quiet",
        "empty",
        "length",
        "content_filter",
        "insufficient_system_resource",
        "ineligible",
        "purpose",
    ] {
        let (fixture0, seen) = notification_fixture();
        let mut fixture = fixture0;
        fixture.scope.quiet = mode == "quiet";
        fixture.scope.rules.as_mut().unwrap().eligible = mode != "ineligible";
        fixture.scope.rules.as_mut().unwrap().lang = "fr".into();
        let mut finish = done();
        let said = if mode == "empty" {
            "   ".into()
        } else {
            format!("a{}", "😀".repeat(220))
        };
        finish["choices"][0]["message"]["content"] = json!(said);
        if matches!(
            mode,
            "length" | "content_filter" | "insufficient_system_resource"
        ) {
            finish["choices"][0]["finish_reason"] = json!(mode);
        }
        let mut arguments = json!({"path":"owned.txt","content":"Owned"});
        if mode == "purpose" {
            arguments["description"] = json!("approve.write");
        }
        let (config, peer) = server(vec![tool("write_file", arguments), finish]);
        let mut approvals = 0;
        let result = agent::run(
            &config,
            &user(),
            "Owned fixture",
            &fixture.scope,
            |event| {
                if let AgentEvent::Approval { reply, .. } = event {
                    if mode != "ineligible" {
                        assert!(
                            fixture.runtime().task_count() > 0,
                            "Notification must be admitted before the approval waiter"
                        );
                    }
                    approvals += 1;
                    reply.send(true).unwrap();
                }
            },
            &fixture.cancel,
        );
        assert!(result.is_ok());
        peer.join().unwrap();
        assert_eq!(approvals, 1);
        let expected_count = if mode == "normal" || mode == "purpose" {
            2
        } else if mode == "ineligible" {
            0
        } else {
            1
        };
        let got = await_notices(&fixture, &seen, expected_count);
        if got.len() != expected_count {
            let diagnostic = json!({"mode":mode,"expected":expected_count,"got":got,"result":result.as_ref().ok().map(|result|json!({"finishReason":result["finishReason"],"content":result["content"]}))});
            eprintln!("ASK_NOTICE_DETAIL {diagnostic}");
            if let Ok(path) = std::env::var("SCORIA_NOTICE_DIAGNOSTIC") {
                fs::write(path, diagnostic.to_string()).unwrap();
            }
        }
        assert_eq!(
            got.len(),
            expected_count,
            "ASK_NOTICE_DIAGNOSTIC mode={mode}, notifications={got:?}"
        );
        if mode == "ineligible" {
            continue;
        }
        let expected_title = if mode == "purpose" {
            "approve.write".into()
        } else {
            scoria::localization::Localizer::new("fr")
                .unwrap()
                .t("approve.write")
        };
        assert!(
            got.iter()
                .any(|input| input["notification_type"] == "permission_prompt"
                    && input["message"] == expected_title)
        );
        for input in &got {
            let source = oracle(
                json!([{"op":"notice","type":input["notification_type"],"message":input["message"]}]),
            );
            let expected = &source[0]["seen"][0]["facts"];
            assert_eq!(input["notification_type"], expected["notification_type"]);
            assert_eq!(input["message"], expected["message"]);
            assert_eq!(input["title"], expected["extra"]["title"]);
        }
        if mode == "normal" {
            let completed = got
                .iter()
                .find(|input| input["notification_type"] == "agent_completed")
                .unwrap();
            assert_eq!(
                completed["message"]
                    .as_str()
                    .unwrap()
                    .encode_utf16()
                    .count(),
                399
            );
        }
    }
}

#[test]
fn failed_and_rule_stopped_turns_never_emit_completion_notification() {
    for stopped in [false, true] {
        let (fixture, seen) = notification_fixture();
        if stopped {
            fixture
                .runtime()
                .service()
                .write_user(&[
                    rule(
                        "Notice",
                        "Notification",
                        vec![json!({"type":"prompt","prompt":"$ARGUMENTS"})],
                    ),
                    rule(
                        "Stop",
                        "PostToolBatch",
                        vec![json!({"type":"stop","reason":"Done now"})],
                    ),
                ])
                .unwrap();
        }
        let mut final_reply = done();
        if !stopped {
            final_reply["_owned_http_status"] = json!(500);
        }
        let mut replies = vec![tool(
            "write_file",
            json!({"path":"owned.txt","content":"Owned"}),
        )];
        if !stopped {
            replies.push(final_reply);
        }
        let (config, peer) = server(replies);
        let (result, _, _) = fixture.run(&config, &user());
        assert_eq!(result.is_ok(), stopped);
        peer.join().unwrap();
        let got = await_notices(&fixture, &seen, 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["notification_type"], "permission_prompt");
        if stopped {
            assert_eq!(
                result.unwrap()["nativeRuleStop"],
                "Stopped by the rule “Stop”: Done now"
            );
        }
    }
}
