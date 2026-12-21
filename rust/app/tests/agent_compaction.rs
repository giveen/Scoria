use scoria::{
    agent::{self, AgentContext, AgentEvent, CompactionPolicy},
    providers::{CompletionOptions, ProviderConfig},
    store::Store,
    user_context::UserContext,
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

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-agent-compact-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("workspace")).unwrap();
        Self(root)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn reply(content: &str) -> Value {
    json!({"choices":[{"message":{"content":content},"finish_reason":"stop"}],"usage":{"total_tokens":2}})
}
fn tool(name: &str, args: Value) -> Value {
    json!({"choices":[{"message":{"content":"Working","tool_calls":[{"id":"loop-call","type":"function","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}],"usage":{"total_tokens":4}})
}
fn server(replies: Vec<Value>) -> (ProviderConfig, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let until = Instant::now() + Duration::from_secs(5);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            Instant::now() < until,
                            "Expected model request never arrived"
                        );
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let n = socket.read(&mut buffer).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(split) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                    let length = String::from_utf8_lossy(&bytes[..split])
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|value| value.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    if bytes.len() >= split + 4 + length {
                        requests.push(
                            serde_json::from_slice(&bytes[split + 4..split + 4 + length]).unwrap(),
                        );
                        break;
                    }
                }
            }
            let body = reply.to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        requests
    });
    (
        ProviderConfig {
            id: "custom".into(),
            base_url: address,
            model: "compact-fixture".into(),
            ..Default::default()
        },
        handle,
    )
}
fn scope(f: &Fixture, originals: &[Value], limit: u64) -> AgentContext {
    AgentContext {
        project: false,
        cwd: f.0.join("workspace"),
        private_root: f.0.join("profile"),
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
        compaction: Some(CompactionPolicy {
            originals: Arc::new(originals.to_vec()),
            user_context: None,
            limit,
            window: 100000,
            output: 2000,
            level: 0,
        }),
    }
}

#[test]
fn tool_growth_compacts_wire_context_preserves_full_checkpoints_and_reinjects_global_images() {
    let f = Fixture::new();
    let text = "ordinary words about ongoing work ".repeat(1200);
    fs::write(f.0.join("workspace/details.txt"), &text).unwrap();
    let original = vec![json!({"role":"user","content":"Finish the task","nativeUi":"kept"})];
    let store = Store::new(f.0.join("profile/store"));
    store.write("context",&json!({"version":1,"instructions":"Standing words stay in every model request","files":[{"id":"picture","name":"context.png","kind":"image","width":1,"height":1}]})).unwrap();
    store
        .write(
            "context/picture",
            &json!({"url":"data:image/png;base64,AA=="}),
        )
        .unwrap();
    let context = Arc::new(UserContext::new(store).snapshot().unwrap());
    let wire = context.with_pictures(&original);
    let mut scope = scope(&f, &original, 3000);
    scope.compaction.as_mut().unwrap().user_context = Some(context.clone());
    let (config, server) = server(vec![
        tool("read_file", json!({"path":"details.txt"})),
        reply("Read details.txt. Keep working from the saved result."),
        reply("Finished"),
    ]);
    let mut checkpoints = Vec::new();
    let result = agent::run_with_options(
        &config,
        &wire,
        &context.prompt(),
        &scope,
        &CompletionOptions::default(),
        |event| {
            if let AgentEvent::Checkpoint(messages) = event {
                checkpoints.push(messages)
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[1]["tools"].is_null());
    assert!(
        requests[1]["messages"]
            .to_string()
            .contains("ordinary words about ongoing work")
    );
    assert!(
        !requests[2]["messages"]
            .to_string()
            .contains("ordinary words about ongoing work")
    );
    assert!(
        requests[2]["messages"]
            .to_string()
            .contains("Read details.txt")
    );
    assert!(
        requests[2]["messages"]
            .to_string()
            .contains("Go on with the task")
    );
    assert!(
        requests[2]["messages"]
            .to_string()
            .contains("Standing words stay")
    );
    assert_eq!(
        requests[2]["messages"]
            .to_string()
            .matches("data:image/png;base64,AA==")
            .count(),
        1
    );
    let saved = scoria::compaction::append_steps(
        &original,
        result["messages"].as_array().unwrap(),
        wire.len(),
    );
    assert_eq!(saved[0], original[0]);
    assert!(
        saved
            .iter()
            .any(|entry| entry["role"] == "compact" && entry["resume"] == true)
    );
    assert!(saved.iter().any(|entry| {
        entry["role"] == "tool"
            && entry["content"]
                .as_str()
                .unwrap()
                .contains("ordinary words about ongoing work")
    }));
    assert!(!json!(saved).to_string().contains("data:image"));
    assert_eq!(result["usage"]["total_tokens"], 8);
    assert!(
        checkpoints
            .iter()
            .any(|messages| messages.iter().any(|entry| entry["role"] == "compact"))
    );
}

#[test]
fn failed_summary_preserves_completed_effect_and_never_replays_the_write() {
    let f = Fixture::new();
    let original = vec![json!({"role":"user","content":"Write the requested content"})];
    let scope = scope(&f, &original, 1000);
    let content = "ordinary words for the file ".repeat(1200);
    let (config, server) = server(vec![
        tool(
            "write_file",
            json!({"path":"written.txt","content":content}),
        ),
        reply(""),
    ]);
    let mut approvals = 0;
    let mut checkpoints = Vec::new();
    let result = agent::run(
        &config,
        &original,
        "",
        &scope,
        |event| match event {
            AgentEvent::Approval { reply, .. } => {
                approvals += 1;
                reply.send(true).unwrap();
            }
            AgentEvent::Checkpoint(messages) => checkpoints.push(messages),
            _ => {}
        },
        &AtomicBool::new(false),
    );
    assert!(result.is_err());
    assert_eq!(approvals, 1);
    assert_eq!(
        fs::read_to_string(f.0.join("workspace/written.txt")).unwrap(),
        content
    );
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[1]["tools"].is_null());
    let saved = checkpoints.last().unwrap();
    assert_eq!(saved[0], original[0]);
    assert_eq!(saved.last().unwrap()["role"], "tool");
    assert!(!saved.iter().any(|entry| entry["role"] == "compact"));
}

#[test]
fn cancellation_after_tool_checkpoint_stops_before_any_paid_summary() {
    let f = Fixture::new();
    fs::write(
        f.0.join("workspace/details.txt"),
        "ordinary words ".repeat(1500),
    )
    .unwrap();
    let original = vec![json!({"role":"user","content":"Read the file"})];
    let scope = scope(&f, &original, 1000);
    let (config, server) = server(vec![tool("read_file", json!({"path":"details.txt"}))]);
    let cancel = AtomicBool::new(false);
    let mut saved = Vec::new();
    let result = agent::run(
        &config,
        &original,
        "",
        &scope,
        |event| {
            if let AgentEvent::Checkpoint(messages) = event {
                if messages.last().unwrap()["role"] == "tool" {
                    cancel.store(true, Ordering::SeqCst);
                }
                saved = messages
            }
        },
        &cancel,
    );
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert_eq!(server.join().unwrap().len(), 1);
    assert_eq!(saved.last().unwrap()["role"], "tool");
}

#[test]
fn disabled_budget_preserves_the_regular_tool_loop_without_summary_calls() {
    for disabled in [false, true] {
        let f = Fixture::new();
        fs::write(
            f.0.join("workspace/details.txt"),
            "ordinary words ".repeat(1500),
        )
        .unwrap();
        let original = vec![json!({"role":"user","content":"Read the file"})];
        let mut scope = scope(&f, &original, 0);
        if disabled {
            scope.compaction = None;
        }
        let (config, server) = server(vec![
            tool("read_file", json!({"path":"details.txt"})),
            reply("Finished"),
        ]);
        let result = agent::run(
            &config,
            &original,
            "",
            &scope,
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests.iter().all(|request| request["tools"].is_array()));
        assert!(
            !result["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["role"] == "compact")
        );
    }
}

#[test]
fn repeated_compactions_fold_prior_summaries_without_losing_saved_tool_steps() {
    let f = Fixture::new();
    fs::write(
        f.0.join("workspace/first.txt"),
        "first material ".repeat(1400),
    )
    .unwrap();
    fs::write(
        f.0.join("workspace/second.txt"),
        "second material ".repeat(1400),
    )
    .unwrap();
    let original = vec![json!({"role":"user","content":"Read both files and finish"})];
    let scope = scope(&f, &original, 3000);
    let (config, server) = server(vec![
        tool("read_file", json!({"path":"first.txt"})),
        reply("Read first.txt; saved the first result."),
        tool("read_file", json!({"path":"second.txt"})),
        reply("Read first.txt and second.txt; keep working."),
        reply("Finished"),
    ]);
    let result = agent::run(
        &config,
        &original,
        "",
        &scope,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 5);
    assert!(requests[1]["tools"].is_null());
    assert!(requests[3]["tools"].is_null());
    let second_summary = requests[3]["messages"].to_string();
    assert!(second_summary.contains("Read first.txt; saved the first result"));
    assert!(second_summary.contains("second material"));
    assert!(!second_summary.contains("first material"));
    let saved = result["messages"].as_array().unwrap();
    assert_eq!(
        saved
            .iter()
            .filter(|entry| entry["role"] == "compact")
            .count(),
        2
    );
    assert_eq!(
        saved.iter().filter(|entry| entry["role"] == "tool").count(),
        2
    );
    assert!(saved.iter().any(|entry| {
        entry["content"]
            .as_str()
            .is_some_and(|text| text.contains("first material"))
    }));
    assert_eq!(result["usage"]["total_tokens"], 14);
}
