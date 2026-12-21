//! Source transient provider outage continuation: loopback streams that fail
//! mid-response resume in the same turn without replaying completed tools.
use scoria::{
    agent::{self, AgentContext, AgentEvent},
    permissions::{Mode, ModeHandle},
    providers::{self, ProviderConfig, ProviderError},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

struct Reply {
    status: u16,
    content_type: &'static str,
    body: String,
}

fn sse(events: &[Value], done: bool) -> Reply {
    let mut body = String::new();
    for event in events {
        body.push_str(&format!("data: {event}\n\n"));
    }
    if done {
        body.push_str("data: [DONE]\n\n");
    }
    Reply {
        status: 200,
        content_type: "text/event-stream",
        body,
    }
}

fn json_reply(status: u16, value: Value) -> Reply {
    Reply {
        status,
        content_type: "application/json",
        body: value.to_string(),
    }
}

fn overload_stream(content: Option<&str>) -> Reply {
    let mut events = Vec::new();
    if let Some(content) = content {
        events.push(json!({"choices":[{"delta":{"content":content}}]}));
    }
    events.push(json!({"error":{"code":"server_error","message":"Our servers are currently overloaded. Please try again later."}}));
    sse(&events, false)
}

fn tool_call_stream(id: &str, name: &str, arguments: Value) -> Reply {
    sse(
        &[
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":name,"arguments":arguments.to_string()}}]}}]}),
            json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}),
        ],
        true,
    )
}

fn text_stream(text: &str) -> Reply {
    sse(
        &[
            json!({"choices":[{"delta":{"content":text}}]}),
            json!({"choices":[{"delta":{},"finish_reason":"stop"}]}),
        ],
        true,
    )
}

struct MockServer {
    address: String,
    requests: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl MockServer {
    fn new(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let running = stop.clone();
        let thread = thread::spawn(move || {
            let mut index = 0;
            while !running.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_nodelay(true);
                        let reply = replies.get(index).map(|reply| Reply {
                            status: reply.status,
                            content_type: reply.content_type,
                            body: reply.body.clone(),
                        });
                        index += 1;
                        let recorded = recorded.clone();
                        thread::spawn(move || {
                            let _ = handle(stream, reply, recorded);
                        });
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            address,
            requests,
            stop,
            thread: Some(thread),
        }
    }
    fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
    fn config(&self) -> ProviderConfig {
        ProviderConfig {
            id: "openrouter".into(),
            name: "OpenRouter".into(),
            base_url: self.address.clone(),
            api_key: "fixture".into(),
            model: "fixture-model".into(),
            kind: "openai".into(),
        }
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn handle(
    mut stream: TcpStream,
    reply: Option<Reply>,
    recorded: Arc<Mutex<Vec<Value>>>,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    let split;
    loop {
        let read = stream.read(&mut buffer)?;
        if read == 0 {
            return Ok(());
        }
        bytes.extend_from_slice(&buffer[..read]);
        if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&bytes[..at]);
            let length = head
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("content-length:")
                        .map(|value| value.trim().parse::<usize>().unwrap())
                })
                .unwrap_or(0);
            if bytes.len() >= at + 4 + length {
                split = (at + 4, length);
                break;
            }
        }
    }
    let body =
        serde_json::from_slice::<Value>(&bytes[split.0..split.0 + split.1]).unwrap_or(Value::Null);
    recorded.lock().unwrap().push(body);
    let reply = reply.unwrap_or(Reply {
        status: 500,
        content_type: "application/json",
        body: r#"{"error":{"message":"No fixture reply"}}"#.into(),
    });
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.status,
        if reply.status == 200 { "OK" } else { "Error" },
        reply.content_type,
        reply.body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(reply.body.as_bytes())?;
    stream.flush()
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-retry-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("workspace")).unwrap();
        fs::write(path.join("workspace/fixture.txt"), "fixture content\n").unwrap();
        Self(path)
    }
    fn scope(&self) -> AgentContext {
        AgentContext {
            plans: None,
            questions: None,
            quiet: false,
            rules: None,
            compaction: None,
            project: false,
            cwd: self.0.join("workspace"),
            private_root: self.0.join("profile"),
            permission_mode: ModeHandle::new(Mode::Full),
            permission_grants: None,
            mcp: BTreeMap::new(),
            skills: None,
            routines: None,
            helpers: None,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn initial() -> Vec<Value> {
    vec![json!({"role":"user","content":"TASK"})]
}

fn options() -> providers::CompletionOptions {
    providers::CompletionOptions {
        effort: Some("high".into()),
        session: "fixture-session".into(),
        ..Default::default()
    }
}

fn messages_text(request: &Value) -> String {
    request["messages"].to_string()
}

#[test]
fn transient_stream_failure_resumes_and_completed_tools_run_once() {
    let fixture = Fixture::new();
    let server = MockServer::new(vec![
        tool_call_stream("read-once", "read_file", json!({"path":"fixture.txt"})),
        overload_stream(Some("Part of the reply was saved.")),
        text_stream("Work continued."),
    ]);
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let cancel = AtomicBool::new(false);
    let result = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture system",
        &fixture.scope(),
        &options(),
        &[0, 0, 0],
        |event| match event {
            AgentEvent::Delta(text) => log.lock().unwrap().push(format!("delta:{text}")),
            AgentEvent::Checkpoint(messages) => log
                .lock()
                .unwrap()
                .push(format!("checkpoint:{}", Value::Array(messages))),
            _ => {}
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(result["content"], "Work continued.");
    assert_eq!(result["finishReason"], "stop");
    let requests = server.requests();
    assert_eq!(
        requests.len(),
        3,
        "initial tool turn, failed stream, resumed turn"
    );
    // All three requests keep the same model, effort and session.
    for request in &requests {
        assert_eq!(request["model"], "fixture-model");
        assert_eq!(request["reasoning_effort"], "high");
    }
    // The completed tool ran once; its result is replayed on the resumed request once.
    let first_after_tool = &requests[1]["messages"];
    assert_eq!(
        first_after_tool
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "tool"
                && message["content"]
                    .as_str()
                    .is_some_and(|text| text.contains("fixture content")))
            .count(),
        1
    );
    let resumed = &requests[2]["messages"];
    let resumed_list = resumed.as_array().unwrap();
    assert_eq!(
        resumed_list
            .iter()
            .filter(|message| message["role"] == "tool"
                && message["content"]
                    .as_str()
                    .is_some_and(|text| text.contains("fixture content")))
            .count(),
        1,
        "completed tool result is not duplicated"
    );
    assert_eq!(
        resumed_list
            .iter()
            .filter(|message| message["role"] == "assistant"
                && message["content"] == "Part of the reply was saved.")
            .count(),
        1,
        "partial visible text is retained exactly once"
    );
    let notes: Vec<_> = resumed_list
        .iter()
        .filter(|message| {
            message["role"] == "user"
                && message["content"]
                    .as_str()
                    .is_some_and(|text| text.contains("temporary provider failure"))
        })
        .collect();
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0]["content"]
            .as_str()
            .unwrap()
            .contains("without asking the user to press Retry")
    );
    assert!(
        resumed_list
            .iter()
            .filter(|message| message["role"] == "assistant" && message.get("tool_calls").is_some())
            .all(|message| message["tool_calls"][0]["id"] == "read-once")
    );
    // Event stream: partial delta and checkpoint happen before the reconnecting note.
    let events = events.lock().unwrap();
    let partial_checkpoint = events
        .iter()
        .position(|event| {
            event.starts_with("checkpoint:") && event.contains("Part of the reply was saved.")
        })
        .expect("partial content checkpoint");
    let note_checkpoint = events
        .iter()
        .position(|event| {
            event.starts_with("checkpoint:") && event.contains("temporary provider failure")
        })
        .expect("reconnect note checkpoint");
    assert!(partial_checkpoint < note_checkpoint);
    assert!(
        events
            .iter()
            .any(|event| event == "delta:Part of the reply was saved.")
    );
    assert!(events.iter().any(|event| event == "delta:Work continued."));
    // The saved final history has partial text, reconnect note and tool result once.
    let final_messages = result["messages"].as_array().unwrap();
    assert_eq!(
        final_messages
            .iter()
            .filter(|message| message["content"] == "Part of the reply was saved.")
            .count(),
        1
    );
    assert_eq!(
        final_messages
            .iter()
            .filter(|message| message["role"] == "user"
                && message["nativeAgentNote"] == true
                && message["content"]
                    .as_str()
                    .is_some_and(|text| text.contains("temporary provider failure")))
            .count(),
        1,
        "the recovery note is hidden app context, not a user bubble"
    );
}

#[test]
fn interrupted_incomplete_tool_call_is_discarded_and_a_fresh_call_runs_once() {
    let fixture = Fixture::new();
    let partial_tool = sse(
        &[
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"incomplete","type":"function","function":{"name":"write_file","arguments":"{\"path\":\"bad.txt\""}}]}}]}),
            json!({"error":{"code":"server_error","message":"overloaded"}}),
        ],
        false,
    );
    let server = MockServer::new(vec![
        partial_tool,
        tool_call_stream(
            "fresh-complete",
            "write_file",
            json!({"path":"fresh.txt","content":"fresh write"}),
        ),
        text_stream("Done"),
    ]);
    let cancel = AtomicBool::new(false);
    let result = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture system",
        &fixture.scope(),
        &options(),
        &[0, 0],
        |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(result["content"], "Done");
    assert!(!fixture.0.join("workspace/bad.txt").exists());
    assert_eq!(
        fs::read_to_string(fixture.0.join("workspace/fresh.txt")).unwrap(),
        "fresh write"
    );
    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    let resumed = messages_text(&requests[2]);
    assert!(
        !resumed.contains("incomplete"),
        "partial tool call never enters history"
    );
    let list = requests[2]["messages"].as_array().unwrap();
    assert_eq!(
        list.iter()
            .filter(
                |message| message["role"] == "tool" && message["tool_call_id"] == "fresh-complete"
            )
            .count(),
        1
    );
    assert_eq!(
        list.iter()
            .filter(|message| message["role"] == "assistant"
                && message["content"]
                    .as_str()
                    .is_some_and(|text| text.contains("temporary provider failure")))
            .count(),
        0,
        "no reconnect note when the failed stream had only tool activity"
    );
    let user_messages: Vec<_> = list
        .iter()
        .filter(|message| message["role"] == "user")
        .collect();
    assert!(
        user_messages
            .iter()
            .any(|message| message["content"] == "TASK")
    );
    assert!(user_messages.iter().any(|message| {
        message["content"]
            .as_str()
            .is_some_and(|text| text.contains("temporary provider failure"))
    }));
    assert_eq!(
        user_messages.len(),
        2,
        "only the task and the hidden recovery note"
    );
    assert!(fixture.0.join("workspace/fresh.txt").exists());
}

#[test]
fn shared_outage_budget_is_not_reset_by_a_successful_step() {
    let fixture = Fixture::new();
    // One wait only: the first failure consumes it; a later failure in the same
    // turn must not get a fresh budget after the successful tool step.
    let server = MockServer::new(vec![
        overload_stream(None),
        tool_call_stream("read-once", "read_file", json!({"path":"fixture.txt"})),
        overload_stream(None),
    ]);
    let cancel = AtomicBool::new(false);
    let result = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture",
        &fixture.scope(),
        &options(),
        &[0],
        |_| {},
        &cancel,
    );
    assert!(result.is_err(), "second outage exhausts the shared budget");
    let requests = server.requests();
    assert_eq!(
        requests.len(),
        3,
        "initial outage, retry with tool call, final outage"
    );
    assert!(
        messages_text(&requests[1]).contains("temporary provider failure"),
        "retry carries the reconnect note"
    );
    assert!(messages_text(&requests[2]).contains("fixture content"));

    // With two waits the same two outages both resume and the turn completes.
    let server = MockServer::new(vec![
        overload_stream(None),
        tool_call_stream("read-once", "read_file", json!({"path":"fixture.txt"})),
        overload_stream(Some("Partial again")),
        text_stream("Finished after two outages"),
    ]);
    let result = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture",
        &fixture.scope(),
        &options(),
        &[0, 0],
        |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(result["content"], "Finished after two outages");
    assert_eq!(server.requests().len(), 4);
}

#[test]
fn non_retryable_failures_do_not_retry_and_partial_text_is_kept() {
    let fixture = Fixture::new();
    let cancel = AtomicBool::new(false);

    // HTTP auth failure: one request, no retry.
    let server = MockServer::new(vec![json_reply(
        401,
        json!({"error":{"code":"invalid_api_key","message":"Incorrect API key provided"}}),
    )]);
    let error = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture",
        &fixture.scope(),
        &options(),
        &[0, 0],
        |_| {},
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("HTTP 401"), "{error}");
    assert_eq!(server.requests().len(), 1);

    // Content refusal mid-stream keeps visible text but does not continue.
    let server = MockServer::new(vec![sse(
        &[
            json!({"choices":[{"delta":{"content":"KEPT"}}]}),
            json!({"type":"error","error":{"type":"content_filter","message":"Refused"}}),
        ],
        false,
    )]);
    let events = Arc::new(Mutex::new(Vec::new()));
    let log = events.clone();
    let error = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture",
        &fixture.scope(),
        &options(),
        &[0, 0],
        |event| {
            if let AgentEvent::Checkpoint(messages) = event {
                log.lock().unwrap().push(Value::Array(messages).to_string());
            }
        },
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("content_filter"), "{error}");
    assert_eq!(server.requests().len(), 1);
    let saved = events.lock().unwrap();
    assert!(saved.iter().any(|checkpoint| checkpoint.contains("KEPT")));

    // Malformed stream JSON is a protocol error, never a retry loop.
    let server = MockServer::new(vec![Reply {
        status: 200,
        content_type: "text/event-stream",
        body: "data: {invalid json}\n\n".into(),
    }]);
    let error = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture",
        &fixture.scope(),
        &options(),
        &[0, 0],
        |_| {},
        &cancel,
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Invalid JSON in provider stream"),
        "{error}"
    );
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn http_503_before_stream_retries_and_nonstream_json_success_finishes() {
    let fixture = Fixture::new();
    let server = MockServer::new(vec![
        json_reply(
            503,
            json!({"error":{"type":"server_error","message":"temporarily unavailable"}}),
        ),
        json_reply(
            200,
            json!({"choices":[{"message":{"role":"assistant","content":"JSON done"},"finish_reason":"stop"}],"usage":{"total_tokens":2}}),
        ),
    ]);
    let cancel = AtomicBool::new(false);
    let result = agent::run_with_options_and_waits(
        &server.config(),
        &initial(),
        "Fixture",
        &fixture.scope(),
        &options(),
        &[0, 0],
        |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(result["content"], "JSON done");
    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert!(messages_text(&requests[1]).contains("temporary provider failure"));
    assert!(
        requests[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .all(|message| message["role"] != "assistant")
    );
}

#[test]
fn cancellation_during_backoff_stops_without_another_request() {
    let fixture = Fixture::new();
    let server = MockServer::new(vec![overload_stream(Some("PART"))]);
    let cancel = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let worker_cancel = cancel.clone();
    let scope = fixture.scope();
    let config = server.config();
    let started = Instant::now();
    let worker = thread::spawn(move || {
        agent::run_with_options_and_waits(
            &config,
            &initial(),
            "Fixture",
            &scope,
            &options(),
            &[60_000],
            |event| {
                if let AgentEvent::Delta(text) = event
                    && text == "PART"
                {
                    let _ = tx.send(());
                }
            },
            &worker_cancel,
        )
    });
    rx.recv_timeout(Duration::from_secs(5))
        .expect("partial delta before backoff");
    thread::sleep(Duration::from_millis(80));
    cancel.store(true, Ordering::Release);
    let error = worker.join().unwrap().unwrap_err();
    assert!(error.to_string().contains("Request cancelled"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(server.requests().len(), 1, "no new request after End");

    // Stopping before the loop sends no request at all.
    let idle = MockServer::new(Vec::new());
    let stop = AtomicBool::new(true);
    let error = agent::run_with_options_and_waits(
        &idle.config(),
        &initial(),
        "Fixture",
        &fixture.scope(),
        &options(),
        &[60_000],
        |_| {},
        &stop,
    )
    .unwrap_err();
    assert!(error.to_string().contains("Request cancelled"));
    assert!(idle.requests().is_empty());
}

#[test]
fn source_failure_classification_matrix() {
    let openai = ProviderConfig {
        id: "openai".into(),
        ..Default::default()
    };
    let local = ProviderConfig {
        id: "local".into(),
        ..Default::default()
    };
    let info = |status: u16, code: &str, message: &str| providers::FailureInfo {
        status,
        code: code.into(),
        message: message.into(),
    };
    let overload = "Our servers are currently overloaded. Please try again later.";
    // Known transient statuses and codes.
    for status in [408, 409, 429, 500, 502, 503, 504, 529] {
        assert!(
            providers::is_transient_info("openai", &info(status, "", "x")),
            "{status}"
        );
    }
    for code in [
        "server_error",
        "internal_server_error",
        "server_overloaded",
        "server_is_overloaded",
        "overloaded_error",
        "service_unavailable",
        "service_unavailable_error",
        "temporarily_unavailable",
        "rate_limit_exceeded",
        "rate_limit_error",
        "slow_down",
    ] {
        assert!(
            providers::is_transient_info("openai", &info(0, code, "x")),
            "{code}"
        );
    }
    // The exact GPT overload wording with no code works only for OpenAI/ChatGPT.
    assert!(providers::is_transient_info(
        "openai",
        &info(0, "", overload)
    ));
    assert!(providers::is_transient_info(
        "chatgpt",
        &info(
            0,
            "",
            "  our servers are\ncurrently overloaded. please try again later. "
        )
    ));
    assert!(!providers::is_transient_info(
        "openrouter",
        &info(0, "", overload)
    ));
    assert!(!providers::is_transient_info(
        "openai",
        &info(0, "unknown", overload)
    ));
    // Permanent codes win over a transient status.
    for code in [
        "insufficient_quota",
        "billing_error",
        "content_filter",
        "credit_balance_exhausted",
        "organization_spend_limit_exceeded",
        "project_spend_limit_exceeded",
        "organization_usage_limit_exceeded",
    ] {
        assert!(
            !providers::is_transient_info("openai", &info(429, code, "x")),
            "{code}"
        );
    }
    assert!(!providers::is_transient_info(
        "openai",
        &info(401, "", "bad key")
    ));
    assert!(!providers::is_transient_info(
        "openai",
        &info(400, "", "bad request")
    ));
    // Local model failures (HTTP 500 or code without network) are not waited out.
    assert!(!providers::is_transient_info(
        "local",
        &info(500, "", "model does not fit")
    ));
    assert!(!providers::is_transient_info(
        "local",
        &info(0, "server_error", "x")
    ));
    assert!(providers::is_transient_info(
        "local",
        &info(0, "network", "connection refused")
    ));
    assert!(providers::is_transient_info(
        "openai",
        &info(0, "network", "connection refused")
    ));
    // Cancellation and protocol errors never retry.
    assert!(!providers::is_transient_info(
        "openai",
        &info(0, "cancelled", "Request cancelled")
    ));
    assert!(!providers::is_transient_info(
        "openai",
        &info(0, "protocol", "Invalid JSON in provider stream")
    ));

    // Structured and adapter-text errors classify to the same fields.
    let failure = anyhow::Error::new(ProviderError::new(
        503,
        "server_error",
        "overloaded",
        "HTTP 503: overloaded",
    ));
    assert!(providers::transient_failure(&openai, &failure));
    // Source keeps local 503/network retries but never waits out a local HTTP 500.
    assert!(providers::transient_failure(&local, &failure));
    let local_model = anyhow::Error::new(ProviderError::new(
        500,
        "server_error",
        "model does not fit",
        "HTTP 500: model does not fit",
    ));
    assert!(!providers::transient_failure(&local, &local_model));
    assert!(providers::transient_failure(&openai, &local_model));
    let parsed = providers::failure_info(&anyhow::anyhow!(
        "Provider stream error: {{\"error\":{{\"type\":\"server_error\",\"message\":\"busy\"}}}}"
    ));
    assert_eq!(parsed.code, "server_error");
    assert_eq!(parsed.message, "busy");
    let parsed = providers::failure_info(&anyhow::anyhow!("HTTP 429: too many requests"));
    assert_eq!(parsed.status, 429);
    assert_eq!(parsed.code, "");
    assert!(providers::is_transient_info("openai", &parsed));
    let parsed = providers::failure_info(&anyhow::anyhow!("Invalid JSON in provider stream"));
    assert_eq!(parsed.code, "protocol");
    assert!(!providers::is_transient_info("openai", &parsed));
    let parsed = providers::failure_info(&anyhow::anyhow!("Provider disconnected while streaming"));
    assert_eq!(parsed.code, "network");
    assert!(providers::is_transient_info("local", &parsed));
}
