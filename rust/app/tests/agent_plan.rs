use scoria::{
    agent::{self, AgentContext, AgentEvent, PlanContext},
    permissions::{Mode, ModeHandle},
    providers::ProviderConfig,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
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
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-live-plan-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("workspace")).unwrap();
        let scope = AgentContext {
            plans: Some(PlanContext::default()),
            questions: None,
            quiet: false,
            rules: None,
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
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
    fn run(
        &self,
        config: &ProviderConfig,
        initial: &[Value],
    ) -> (anyhow::Result<Value>, Vec<Value>) {
        let mut saved = vec![];
        let result = agent::run(
            config,
            initial,
            "Owned plan fixture",
            &self.scope,
            |event| match event {
                AgentEvent::Checkpoint(messages) => saved = messages,
                AgentEvent::Approval { reply, .. } => {
                    reply.send(true).unwrap();
                }
                _ => {}
            },
            &self.cancel,
        );
        (result, saved)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(rules) = &self.scope.rules {
            rules.runtime.shutdown_blocking().unwrap();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn source_task_rules_run_before_plan_mutation_and_before_proof_gate() {
    for event_name in ["TaskCreated", "TaskCompleted"] {
        let mut fixture = Fixture::new();
        fs::write(fixture.scope.cwd.join("first.txt"), "A real observation").unwrap();
        let runtime = scoria::rules::RulesRuntime::new(
            fixture.root.join("home"),
            fixture.scope.private_root.clone(),
            None,
        )
        .unwrap();
        runtime.service().write_user(&[json!({"id":"gate","name":"Gate","event":event_name,"then":[{"type":"prompt","prompt":"$ARGUMENTS"}]})]).unwrap();
        let seen = Arc::new(std::sync::Mutex::new(vec![]));
        let capture = seen.clone();
        let mut rules =
            agent::RuleContext::new(runtime, "owned-chat", "en", fixture.cancel.clone());
        rules.eligible = true;
        rules.prompt = Some(Arc::new(move |request| {
            let input: Value =
                serde_json::from_str(request.messages[1]["content"].as_str().unwrap()).unwrap();
            capture.lock().unwrap().push(input);
            Box::pin(async { Ok(json!("{\"ok\":false,\"reason\":\"Owned refusal\"}")) })
        }));
        fixture.scope.rules = Some(rules);
        let proof_calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let proof_seen = proof_calls.clone();
        fixture.scope.plans.as_mut().unwrap().proof = Some(Arc::new(move |_| {
            proof_seen.fetch_add(1, Ordering::AcqRel);
            Ok(json!({"by":"observed","saw":[]}))
        }));
        let args = if event_name == "TaskCreated" {
            json!({"action":"start","steps":["Read first","Read second"]})
        } else {
            json!({"action":"done","step":1,"proof":"Read first.txt and verified A real observation."})
        };
        let mut replies = vec![];
        let mut initial = user();
        if event_name == "TaskCompleted" {
            initial.insert(0, json!({"role":"assistant","plan":plan()}));
            replies.push(tool("read_file", json!({"path":"first.txt"})));
        }
        replies.push(tool("plan", args.clone()));
        replies.push(done("Progress"));
        if event_name == "TaskCompleted" {
            replies.extend([done("Progress"), done("End")]);
        }
        let (config, peer) = server(replies);
        let (result, saved) = fixture.run(&config, &initial);
        assert!(result.is_ok());
        peer.join().unwrap();
        assert_eq!(proof_calls.load(Ordering::Acquire), 0);
        let got = json!({"block":true,"blockReason":"Owned refusal","acted":[{"name":"Gate","block":true}]});
        let source = oracle(&[json!({"op":"rulePlan","args":args,"plan":plan(),"got":got})]);
        let tool = saved
            .iter()
            .find(|m| m["role"] == "tool" && m["name"] == "plan")
            .unwrap();
        assert_eq!(tool["content"], source[0]["text"]);
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["hook_event_name"], source[0]["seen"][0]["event"]);
        for key in ["task_id", "task_subject", "task_description"] {
            assert_eq!(
                seen[0][key], source[0]["seen"][0]["facts"]["extra"][key],
                "{key}"
            );
        }
        if event_name == "TaskCreated" {
            assert!(agent::plan::latest(&saved).is_none());
        } else {
            assert_eq!(
                agent::plan::latest(&saved).unwrap().1["steps"][0]["state"],
                "open"
            );
        }
    }
}

#[test]
fn proof_cancellation_joins_owned_wait_and_keeps_the_step_open() {
    let mut fixture = Fixture::new();
    fs::write(fixture.scope.cwd.join("first.txt"), "A real observation").unwrap();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let returned = Arc::new(AtomicBool::new(false));
    let reaped = returned.clone();
    fixture.scope.plans.as_mut().unwrap().proof = Some(Arc::new(move |request| {
        entered_tx.send(()).unwrap();
        while !request.context.cancel.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(2));
        }
        reaped.store(true, Ordering::Release);
        anyhow::bail!("Owned proof cancelled")
    }));
    let cancel = fixture.cancel.clone();
    let stop = thread::spawn(move || {
        entered_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        cancel.store(true, Ordering::Release);
    });
    let (config, peer) = server(vec![
        tool("read_file", json!({"path":"first.txt"})),
        tool(
            "plan",
            json!({"action":"done","step":1,"proof":"Read first.txt and verified A real observation."}),
        ),
    ]);
    let mut initial = user();
    initial.insert(0, json!({"role":"assistant","plan":plan()}));
    let (result, saved) = fixture.run(&config, &initial);
    assert!(result.is_err());
    stop.join().unwrap();
    assert_eq!(peer.join().unwrap().len(), 2);
    assert!(returned.load(Ordering::Acquire));
    assert_eq!(
        agent::plan::latest(&saved).unwrap().1["steps"][0]["state"],
        "open"
    );
}
fn oracle(cases: &[Value]) -> Value {
    let mut child = Command::new("node")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/agent-plan.cjs"))
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json!(cases).to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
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
        if let Some(at) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            let length = String::from_utf8_lossy(&bytes[..at])
                .lines()
                .find_map(|line| {
                    line.split_once(':')
                        .filter(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                        .map(|(_, v)| v.trim().parse::<usize>().unwrap())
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
        model: "owned-plan".into(),
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        ..Default::default()
    };
    let peer = thread::spawn(move || {
        let mut got = vec![];
        for reply in replies {
            let until = Instant::now() + Duration::from_secs(8);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < until, "Expected model request absent");
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            got.push(request(&mut socket));
            let body = reply.to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
        got
    });
    (config, peer)
}
fn tool(name: &str, args: Value) -> Value {
    json!({"choices":[{"message":{"content":"Working on the plan.","tool_calls":[{"id":uuid::Uuid::new_v4().to_string(),"type":"function","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}],"usage":{"total_tokens":1}})
}
fn done(text: &str) -> Value {
    json!({"choices":[{"message":{"content":text},"finish_reason":"stop"}],"usage":{"total_tokens":1}})
}
fn user() -> Vec<Value> {
    vec![
        json!({"role":"user","content":"Read both owned notes and verify their contents.","text":"Read both owned notes and verify their contents.","unknown":{"keep":true}}),
    ]
}
fn plan() -> Value {
    json!({"id":"owned","made":1,"steps":[{"text":"Read first","state":"open"},{"text":"Read second","state":"open"}],"wait":""})
}
#[test]
fn actual_source_plan_view_and_seen_match_including_finished_wait_and_summaries() {
    assert_eq!(
        json!(agent::plan::idle_context_limit()),
        oracle(&[json!({"op":"warmLimit"})])[0]
    );
    let mut cases = vec![];
    for state in ["open", "done", "dropped"] {
        for later in [false, true] {
            for waiting in [false, true] {
                let mut p = plan();
                p["steps"][0]["state"] = json!(state);
                p["steps"][1]["state"] = json!(state);
                if waiting {
                    p["wait"] = json!("Please sign in.");
                }
                let mut messages = vec![json!({"role":"assistant","plan":p})];
                if later {
                    messages.push(json!({"role":"user","content":"Next task"}));
                }
                for running in [false, true] {
                    cases.push(json!({"op":"view","messages":messages,"running":running,"asking":waiting,"approving":false}));
                }
            }
        }
    }
    let source = oracle(&cases);
    for (case, expected) in cases.iter().zip(source.as_array().unwrap()) {
        let actual = agent::plan::view(
            case["messages"].as_array().unwrap(),
            case["running"] == true,
            case["asking"] == true,
            false,
        )
        .unwrap_or(Value::Null);
        assert_eq!(&actual, expected, "{case}");
    }
    let messages = vec![
        json!({"role":"assistant","plan":plan()}),
        json!({"role":"tool","content":"Updated.\n\nThe plan now:\n→ 1. Read first (under way)\n○ 2. Read second"}),
    ];
    let source = oracle(&[json!({"op":"seen","messages":messages})]);
    assert_eq!(agent::plan::seen(&messages), source[0]);
    let mut finished = plan();
    for s in finished["steps"].as_array_mut().unwrap() {
        s["state"] = json!("done");
    }
    let messages = vec![
        json!({"role":"assistant","plan":finished}),
        json!({"role":"user","content":"App continuation","nativeAgentNote":true}),
    ];
    assert!(
        agent::plan::view(&messages, false, false, false).is_some(),
        "Native flat app notes must retain Source nested-step island behavior"
    );
}
#[test]
fn actual_source_proof_labels_match_all_languages_and_js_coercions() {
    let mut cases = vec![];
    for lang in ["en", "it", "fr", "pt", "ru", "uk", "zh"] {
        for saw in [
            json!([]),
            json!([{"k":"check","command":"owned check"},{"k":"judged"},{"k":"site","errors":0}]),
            json!([{"k":"site","errors":2},{"k":"read","file":"a.txt"},{"k":"shown","file":"b.pdf"},{"k":"opened","count":3}]),
            json!([{"k":"files","added":1,"moved":2,"changed":3,"removed":4},{"k":"ran"}]),
            json!([{"k":"page","title":"  "},{"k":"page","title":"\u{feff}"},{"k":"page","title":42}]),
            json!([{"k":"files","added":"2","changed":false,"removed":null},{"k":"check"},{"k":"read","file":null}]),
            json!([{"k":"check","command":"{file} {command}"},{"k":"page","title":"{title}"}]),
        ] {
            cases.push(json!({"op":"proofSeen","lang":lang,"step":{"saw":saw,"by":"word"}}));
        }
    }
    let source = oracle(&cases);
    for (case, expected) in cases.iter().zip(source.as_array().unwrap()) {
        let lang = scoria::localization::Localizer::new(case["lang"].as_str().unwrap()).unwrap();
        assert_eq!(
            agent::plan::proof_seen(&case["step"], |key, params| lang.format(key, params)),
            expected.as_str().unwrap(),
            "{case}"
        );
    }
}
#[test]
fn actual_source_continuation_wait_quiet_finish_and_answer_semantics_match() {
    for mode in [
        "progress",
        "answer",
        "quiet",
        "length",
        "content_filter",
        "insufficient_system_resource",
        "wait",
    ] {
        let mut fixture = Fixture::new();
        fixture.scope.quiet = mode == "quiet";
        let answer = if mode == "answer" {
            "The verified explanation contains the complete account of both requested notes and their results. ".repeat(4)
        } else {
            "Progress".into()
        };
        let finish = if matches!(
            mode,
            "length" | "content_filter" | "insufficient_system_resource"
        ) {
            mode
        } else {
            "stop"
        };
        let mut p = plan();
        if mode == "wait" {
            p["wait"] = json!("Please choose.");
        }
        let mut initial = user();
        initial.push(json!({"role":"assistant","plan":p}));
        let expected = if matches!(mode, "progress" | "answer") {
            2
        } else {
            0
        };
        let replies = (0..=expected)
            .map(|_| {
                let mut r = done(&answer);
                r["choices"][0]["finish_reason"] = json!(finish);
                r
            })
            .collect();
        let (config, peer) = server(replies);
        let (result, saved) = fixture.run(&config, &initial);
        assert!(result.is_ok(), "{mode}");
        assert_eq!(peer.join().unwrap().len(), expected + 1);
        let notes = saved
            .iter()
            .filter(|m| {
                m["nativeAgentNote"] == true
                    && m["content"]
                        .as_str()
                        .is_some_and(|s| s.contains("your plan still has open steps"))
            })
            .collect::<Vec<_>>();
        assert_eq!(notes.len(), expected, "{mode}");
        let cases=(0..=expected).map(|n|json!({"op":"back","messages":initial,"quiet":mode=="quiet","answered":mode=="answer","finish":finish,"returns":n})).collect::<Vec<_>>();
        let source = oracle(&cases);
        for (n, note) in notes.iter().enumerate() {
            assert_eq!(note["content"], source[n], "{mode}");
        }
        assert_eq!(source[expected], "", "{mode}");
    }
}
#[test]
fn source_nudge_is_once_after_six_real_work_calls_without_a_plan() {
    let fixture = Fixture::new();
    fs::write(fixture.scope.cwd.join("note.txt"), "Owned observation").unwrap();
    let mut replies = (0..7)
        .map(|_| tool("read_file", json!({"path":"note.txt"})))
        .collect::<Vec<_>>();
    replies.push(done("Read the owned note."));
    let (config, peer) = server(replies);
    let (result, saved) = fixture.run(&config, &user());
    assert!(result.is_ok());
    assert_eq!(peer.join().unwrap().len(), 8);
    let source = oracle(&[json!({"op":"nudge","messages":user(),"work":6})]);
    let notes = saved
        .iter()
        .filter(|m| m["nativeAgentNote"] == true)
        .collect::<Vec<_>>();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["content"], source[0]);
}
#[test]
fn source_nested_turn_notes_and_native_flat_notes_have_same_private_preview() {
    let note = json!({"role":"user","content":"App-only plan continuation","text":"App-only plan continuation","nativeAgentNote":true,"attachments":[{"name":"proof.png","image":true}],"content":[{"type":"text","text":"App-only plan continuation"},{"type":"image_url","image_url":{"url":"data:image/png;base64,OWNED"}}]});
    let original = json!({"role":"assistant","content":"Actual saved reply","steps":[note]});
    let source = oracle(&[
        json!({"op":"preview","messages":[{"role":"user","text":"Actual user request"},original]}),
    ]);
    let native = vec![
        json!({"role":"user","text":"Actual user request"}),
        json!({"role":"assistant","content":"Actual saved reply"}),
        note,
    ];
    assert_eq!(scoria::chat_preview::of(&native), source[0]);
}
#[test]
fn real_loop_saves_each_plan_revision_observes_reads_and_runs_actual_proof_gate() {
    let mut fixture = Fixture::new();
    fs::write(fixture.scope.cwd.join("first.txt"), "First verified note").unwrap();
    fs::write(fixture.scope.cwd.join("second.txt"), "Second verified note").unwrap();
    struct ReadOnly;
    impl scoria::plan::proof::ProofIo for ReadOnly {}
    let calls = Arc::new(std::sync::Mutex::new(vec![]));
    let observed = calls.clone();
    fixture.scope.plans.as_mut().unwrap().proof = Some(Arc::new(move |request| {
        observed.lock().unwrap().push(json!({"step":request.step,"log":request.journal.log,"last":request.context.last,"given":request.context.given}));
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(scoria::plan::proof::gate(
                request.journal,
                request.step,
                request.context,
                &ReadOnly,
            ))
    }));
    let (config, peer) = server(vec![
        tool(
            "plan",
            json!({"action":"start","steps":["Read first","Read second"]}),
        ),
        tool("read_file", json!({"path":"first.txt"})),
        tool(
            "plan",
            json!({"action":"done","step":1,"proof":"Read first.txt back and saw First verified note."}),
        ),
        tool("read_file", json!({"path":"second.txt"})),
        tool(
            "plan",
            json!({"action":"done","step":2,"proof":"Read second.txt back and saw Second verified note."}),
        ),
        done("Both notes were read and verified."),
    ]);
    let (result, saved) = fixture.run(&config, &user());
    let result = result.unwrap();
    let requests = peer.join().unwrap();
    let (_, p) = agent::plan::latest(&saved).unwrap();
    assert!(scoria::plan::finished(p));
    assert!(p["steps"][0]["by"].is_string());
    assert!(p["steps"][1]["saw"].is_array());
    assert_eq!(result["messages"], json!(saved));
    assert_eq!(saved[0]["unknown"]["keep"], true);
    assert_eq!(calls.lock().unwrap().len(), 2);
    let gate = calls.lock().unwrap();
    assert_eq!(gate[0]["log"][0]["kind"], "look");
    assert_eq!(gate[0]["log"][0]["text"], "First verified note");
    assert!(gate[1]["last"] == true);
    assert!(
        requests[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["function"]["name"] == "plan")
    );
    assert!(
        !requests.last().unwrap().to_string().contains("\"plan\":{"),
        "App plan metadata must not reach provider wire"
    );
    assert!(agent::plan::view(&saved, false, false, false).is_some());
}
#[test]
fn unavailable_or_invalid_proof_never_closes_step_and_planback_is_bounded() {
    for invalid in [false, true] {
        let mut fixture = Fixture::new();
        fs::write(fixture.scope.cwd.join("first.txt"), "A real observation").unwrap();
        if invalid {
            fixture.scope.plans.as_mut().unwrap().proof = Some(Arc::new(|_| Ok(json!({}))));
        }
        let (config, peer) = server(vec![
            tool("read_file", json!({"path":"first.txt"})),
            tool(
                "plan",
                json!({"action":"done","step":1,"proof":"Read first.txt and verified A real observation."}),
            ),
            done("Progress"),
            done("Progress"),
            done("Stopped after bounded reminders"),
        ]);
        let mut initial = user();
        initial.insert(0, json!({"role":"assistant","plan":plan()}));
        let (result, saved) = fixture.run(&config, &initial);
        assert!(result.is_ok());
        let requests = peer.join().unwrap();
        let (_, p) = agent::plan::latest(&saved).unwrap();
        assert_eq!(p["steps"][0]["state"], "open");
        let error = saved
            .iter()
            .find(|m| m["role"] == "tool" && m["name"] == "plan")
            .unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(error.contains(if invalid {
            "no verified verdict"
        } else {
            "proof reader is unavailable"
        }));
        let notes = saved
            .iter()
            .filter(|m| {
                m["nativeAgentNote"] == true
                    && m["content"]
                        .as_str()
                        .is_some_and(|s| s.contains("you ended your turn"))
            })
            .count();
        assert_eq!(notes, 2);
        assert_eq!(requests.len(), 5);
    }
}
