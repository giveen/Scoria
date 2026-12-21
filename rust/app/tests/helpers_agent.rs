use scoria::{
    agent::{self, AgentContext},
    helpers::runtime::{Report, Runner, Runtime, Session, Tools},
    providers::ProviderConfig,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-helpers-agent-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("workspace")).unwrap();
        Self(path)
    }
    fn scope(&self, helpers: Option<Tools>) -> AgentContext {
        AgentContext {
            project: false,
            plans: None,
            questions: None,
            quiet: false,
            rules: None,
            compaction: None,
            cwd: self.0.join("workspace"),
            private_root: self.0.join("profile"),
            permission_mode: scoria::permissions::ModeHandle::default(),
            permission_grants: None,
            mcp: Default::default(),
            skills: None,
            routines: None,
            helpers,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn server(
    replies: Vec<Value>,
    seen: Option<mpsc::Sender<usize>>,
) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            let split;
            loop {
                let n = socket.read(&mut buffer).unwrap();
                assert_ne!(n, 0);
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(at) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..at]);
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|s| s.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= at + 4 + length {
                        split = (at + 4, length);
                        break;
                    }
                }
            }
            requests.push(serde_json::from_slice(&bytes[split.0..split.0 + split.1]).unwrap());
            let body = reply.to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            if let Some(seen) = &seen {
                let _ = seen.send(requests.len());
            }
        }
        requests
    });
    (address, thread)
}
fn call(id: &str, name: &str, args: Value) -> Value {
    json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": id,
                    "type": "function",
                    "function": {"name": name, "arguments": args.to_string()}
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": {"total_tokens": 2}
    })
}
fn done() -> Value {
    json!({
        "choices": [{"message": {"content": "Finished"}, "finish_reason": "stop"}],
        "usage": {"total_tokens": 2}
    })
}
fn config(address: String) -> ProviderConfig {
    ProviderConfig {
        id: "custom".into(),
        model: "fixture".into(),
        base_url: address,
        ..Default::default()
    }
}
type Started = mpsc::Receiver<(Session, mpsc::Sender<Report>)>;
fn runner_fixture() -> (Runtime, Started, Arc<AtomicUsize>) {
    let (tx, rx) = mpsc::channel();
    let dropped = Arc::new(AtomicUsize::new(0));
    let seen = dropped.clone();
    struct Probe(Arc<AtomicUsize>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }
    let runner: Runner = Arc::new(move |session| {
        let tx = tx.clone();
        let probe = Probe(seen.clone());
        Box::pin(async move {
            let _keep = probe;
            let (reply, wait) = mpsc::channel();
            tx.send((session, reply))
                .map_err(|_| anyhow::anyhow!("fixture receiver closed"))?;
            tokio::task::spawn_blocking(move || wait.recv())
                .await
                .map_err(|_| anyhow::anyhow!("fixture wait pool failed"))?
                .map_err(|_| anyhow::anyhow!("fixture report sender closed"))
        })
    });
    (Runtime::new(runner, Arc::new(|| 10_000)), rx, dropped)
}
fn started(rx: &Started) -> (Session, mpsc::Sender<Report>) {
    rx.recv_timeout(Duration::from_secs(5))
        .expect("helper runner did not start")
}
fn until(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if check() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("condition did not settle");
}
fn tool_contents(request: &Value) -> Vec<String> {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["role"] == "tool")
        .map(|message| message["content"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn helper_tools_register_and_execute_calls_waits_reports_and_reap() {
    let fixture = Fixture::new();
    let (runtime, rx, dropped) = runner_fixture();
    let handle = runtime.conversation("owned-chat", &[]).unwrap();
    let tools = Tools::new(runtime.clone(), handle.clone());
    let (address, peer) = server(
        vec![
            call(
                "spawn",
                "spawn_agent",
                json!({"task_name": "Owned part", "message": "Inspect the fixture file"}),
            ),
            call("list", "list_agents", json!({})),
            call("wait-one", "wait_agent", json!({"timeout_seconds": 5})),
            call(
                "tell",
                "send_message",
                json!({"target": "Owned part", "message": "Now do the follow-up"}),
            ),
            call("wait-two", "wait_agent", json!({"timeout_seconds": 5})),
            done(),
        ],
        None,
    );
    let scope = fixture.scope(Some(tools));
    let run = thread::spawn(move || {
        agent::run(
            &config(address),
            &[json!({"role": "user", "content": "Use helpers"})],
            "Fixture system",
            &scope,
            |_| {},
            &AtomicBool::new(false),
        )
    });
    // First spawn starts an independent helper job.
    let (first, reply) = started(&rx);
    assert_eq!(first.chat().unwrap(), "owned-chat");
    assert_eq!(first.title().unwrap(), "Owned part");
    assert!(!first.cancel.load(Ordering::Acquire));
    reply
        .send(Report {
            final_text: Some("Helper one report".into()),
        })
        .unwrap();
    // Sending a message to the finished helper starts a fresh job on its conversation.
    let (second, reply) = started(&rx);
    assert_eq!(second.title().unwrap(), "Owned part");
    assert!(!second.cancel.load(Ordering::Acquire));
    reply
        .send(Report {
            final_text: Some("Helper two report".into()),
        })
        .unwrap();
    let result = run.join().unwrap().unwrap();
    assert_eq!(result["content"], "Finished");
    let requests = peer.join().unwrap();
    let tools = requests[0]["tools"].as_array().unwrap();
    for name in [
        "spawn_agent",
        "wait_agent",
        "send_message",
        "interrupt_agent",
        "list_agents",
    ] {
        assert!(
            tools.iter().any(|tool| tool["function"]["name"] == name),
            "missing helper tool {name}"
        );
    }
    let system = requests[0]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "system")
        .and_then(|message| message["content"].as_str())
        .unwrap();
    assert!(system.contains("# Helpers"));
    let last = tool_contents(requests.last().unwrap());
    assert!(last[0].contains("Helper “Owned part” started."));
    assert!(last[1].contains("Owned part"));
    assert!(last[3].contains("Owned part"));
    // Reports reach the main agent either through wait_agent or through the
    // automatic helper-news note before its next model request.
    let all = serde_json::to_string(&requests).unwrap();
    assert!(all.contains("Helper one report"));
    assert!(all.contains("Helper two report"));
    until(|| runtime.task_count() == 0);
    assert_eq!(dropped.load(Ordering::Acquire), 2);
    assert_eq!(runtime.stored(&handle).unwrap()[0]["state"], "done");
    runtime.shutdown_blocking().unwrap();
}

#[test]
fn parent_cancel_ends_wait_but_helper_job_keeps_its_own_cancellation() {
    let fixture = Fixture::new();
    let (runtime, rx, dropped) = runner_fixture();
    let handle = runtime.conversation("cancel-chat", &[]).unwrap();
    let tools = Tools::new(runtime.clone(), handle.clone());
    let (seen_tx, seen_rx) = mpsc::channel();
    let (address, peer) = server(
        vec![
            call(
                "spawn",
                "spawn_agent",
                json!({"task_name": "Long part", "message": "Wait on the fixture"}),
            ),
            call("wait", "wait_agent", json!({"timeout_seconds": 30})),
        ],
        Some(seen_tx),
    );
    let scope = fixture.scope(Some(tools));
    let parent = Arc::new(AtomicBool::new(false));
    let cancel = parent.clone();
    let run = thread::spawn(move || {
        agent::run(
            &config(address),
            &[json!({"role": "user", "content": "Start a long helper"})],
            "Fixture system",
            &scope,
            |_| {},
            &cancel,
        )
    });
    let (session, _reply) = started(&rx);
    assert_eq!(session.title().unwrap(), "Long part");
    assert!(!session.cancel.load(Ordering::Acquire));
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "working");
    // Wait until the second model reply was sent, so the agent is in wait_agent.
    assert_eq!(seen_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
    assert_eq!(seen_rx.recv_timeout(Duration::from_secs(5)).unwrap(), 2);
    // The model is now blocked inside wait_agent. Cancel only the parent turn.
    parent.store(true, Ordering::Release);
    let error = run.join().unwrap().unwrap_err().to_string();
    assert!(error.contains("Request cancelled"), "{error}");
    thread::sleep(Duration::from_millis(100));
    // The helper's job was not cancelled or dropped with the parent turn.
    assert!(!session.cancel.load(Ordering::Acquire));
    assert_eq!(runtime.task_count(), 1);
    assert_eq!(dropped.load(Ordering::Acquire), 0);
    assert_eq!(runtime.stored(&handle).unwrap()[0]["state"], "working");
    assert_eq!(peer.join().unwrap().len(), 2);
    // Shutdown uses the helper's own cancellation and reaps the runner once.
    runtime.shutdown_blocking().unwrap();
    assert!(session.cancel.load(Ordering::Acquire));
    assert_eq!(runtime.task_count(), 0);
    assert_eq!(dropped.load(Ordering::Acquire), 1);
    let stored = runtime.stored(&handle).unwrap();
    assert_eq!(stored[0]["state"], "stopped");
    assert_eq!(stored[0]["stoppedBy"], "restart");
}

#[test]
fn interrupt_stops_the_owned_job_and_next_helper_call_reaps_it() {
    let fixture = Fixture::new();
    let (runtime, rx, dropped) = runner_fixture();
    let handle = runtime.conversation("interrupt-chat", &[]).unwrap();
    let tools = Tools::new(runtime.clone(), handle.clone());
    let (address, peer) = server(
        vec![
            call(
                "spawn",
                "spawn_agent",
                json!({"task_name": "Bad part", "message": "Work that must stop"}),
            ),
            call("stop", "interrupt_agent", json!({"target": "Bad part"})),
            done(),
        ],
        None,
    );
    let scope = fixture.scope(Some(tools));
    let run = thread::spawn(move || {
        agent::run(
            &config(address),
            &[json!({"role": "user", "content": "Stop the helper"})],
            "Fixture system",
            &scope,
            |_| {},
            &AtomicBool::new(false),
        )
    });
    let (session, _reply) = started(&rx);
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "working");
    let result = run.join().unwrap().unwrap();
    assert_eq!(result["content"], "Finished");
    assert!(session.cancel.load(Ordering::Acquire));
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "stopped");
    until(|| dropped.load(Ordering::Acquire) == 1);
    // interrupt_agent cancels the owned job; the next helper call reaps it.
    let listed = runtime
        .execute_blocking(&handle, "list_agents", &json!({}), &AtomicBool::new(false))
        .unwrap();
    assert!(listed.contains("Bad part"));
    assert_eq!(runtime.task_count(), 0);
    let stored = runtime.stored(&handle).unwrap();
    assert_eq!(stored[0]["state"], "stopped");
    assert_eq!(stored[0]["stoppedBy"], "agent");
    let requests = peer.join().unwrap();
    let last = tool_contents(requests.last().unwrap());
    assert!(last[0].contains("Helper “Bad part” started."));
    assert!(last[1].contains("“Bad part” is stopped."));
    runtime.shutdown_blocking().unwrap();
}

#[test]
fn agent_injects_unread_helper_reports_and_marks_them_reported() {
    let fixture = Fixture::new();
    let runtime = Runtime::new(scoria::helpers::runner::unconfigured(), Arc::new(|| 10_000));
    let stored = [json!({
        "id": "h1",
        "title": "Inspect",
        "task": "Check files",
        "state": "done",
        "final": "Helper report text",
        "started": 1000,
        "ended": 2000
    })];
    let handle = runtime.conversation("report-chat", &stored).unwrap();
    let tools = Tools::new(runtime.clone(), handle.clone());
    let guard = scoria::helpers::state::WakeGuard {
        turn_active: false,
        record_exists: true,
        chat_exists: true,
        unlocked: true,
        agent: true,
        model_ready: true,
    };
    assert!(runtime.wake_ready(&handle, guard).unwrap());
    let (address, peer) = server(
        vec![json!({
            "choices": [{"message": {"role": "assistant", "content": "Saw the helper report"}, "finish_reason": "stop"}],
            "usage": {"total_tokens": 2}
        })],
        None,
    );
    let scope = fixture.scope(Some(tools));
    let result = agent::run(
        &config(address),
        &[json!({"role": "user", "content": "Continue"})],
        "Fixture system",
        &scope,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result["content"], "Saw the helper report");
    let requests = peer.join().unwrap();
    let wire = requests[0]["messages"].to_string();
    assert!(wire.contains("news of your helpers"), "{wire}");
    assert!(wire.contains("Helper report text"), "{wire}");
    let stored = runtime.stored(&handle).unwrap();
    assert_eq!(stored[0]["reported"], true);
    assert!(!runtime.wake_ready(&handle, guard).unwrap());
    runtime.end_turn(&handle).unwrap();
    let stopped = [json!({
        "id": "h2",
        "title": "Stopped",
        "task": "Wait",
        "state": "stopped",
        "stoppedBy": "user",
        "reported": true,
        "spent": false
    })];
    let other = runtime.conversation("stopped-chat", &stopped).unwrap();
    runtime.end_turn(&other).unwrap();
    assert_eq!(runtime.stored(&other).unwrap()[0]["spent"], true);
    runtime.revoke(&other).unwrap();
    assert!(runtime.stored(&other).is_err());
    runtime.shutdown_blocking().unwrap();
}

#[test]
fn disabled_helpers_are_not_registered_and_model_calls_return_an_error() {
    let fixture = Fixture::new();
    let (address, peer) = server(
        vec![
            call(
                "spawn",
                "spawn_agent",
                json!({"task_name": "Nope", "message": "Should not run"}),
            ),
            done(),
        ],
        None,
    );
    let scope = fixture.scope(None);
    let result = agent::run(
        &config(address),
        &[json!({"role": "user", "content": "Try helpers"})],
        "Fixture system",
        &scope,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result["content"], "Finished");
    let requests = peer.join().unwrap();
    let tools = requests[0]["tools"].as_array().unwrap();
    for name in [
        "spawn_agent",
        "wait_agent",
        "send_message",
        "interrupt_agent",
        "list_agents",
    ] {
        assert!(
            !tools.iter().any(|tool| tool["function"]["name"] == name),
            "disabled helper tool {name} was advertised"
        );
    }
    let last = tool_contents(requests.last().unwrap());
    assert_eq!(last[0], "Error: helpers are not available here.");
}
