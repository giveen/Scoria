use scoria::{
    opencode,
    providers::{self, CompletionOptions, ProviderConfig},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
struct Reply {
    status: u16,
    body: String,
    stall: u8,
}
impl Reply {
    fn ok(body: impl Into<String>) -> Self {
        Self {
            status: 200,
            body: body.into(),
            stall: 0,
        }
    }
    fn error(status: u16, message: &str) -> Self {
        Self {
            status,
            body: json!({"error":{"message":message}}).to_string(),
            stall: 0,
        }
    }
}
struct Server {
    origin: String,
    seen: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    job: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let captured = seen.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let job = thread::spawn(move || {
            let mut replies = VecDeque::from(replies);
            while !flag.load(Ordering::Acquire) {
                let (mut socket, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                socket
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                let mut headers = serde_json::Map::new();
                let mut size = 0;
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    let (name, value) = line.trim_end().split_once(':').unwrap();
                    headers.insert(name.to_lowercase(), json!(value.trim()));
                    if name.eq_ignore_ascii_case("content-length") {
                        size = value.trim().parse().unwrap();
                        assert!(size < 32 * 1024 * 1024);
                    }
                }
                let mut body = vec![0; size];
                reader.read_exact(&mut body).unwrap();
                captured.lock().unwrap().push(json!({"path":path,"headers":headers,"body":serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null)}));
                let reply = replies
                    .pop_front()
                    .unwrap_or_else(|| Reply::error(500, "Unexpected fixture request"));
                if reply.stall != 0 {
                    if reply.stall == 2 {
                        let _=socket.write_all(b"HTTP/1.1 200 fixture\r\nContent-Type: text/event-stream\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n");
                        let _ = socket.flush();
                    }
                    while !flag.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(5));
                    }
                    continue;
                }
                let response = format!(
                    "HTTP/1.1 {} fixture\r\nConnection: close\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nx-ratelimit-remaining-requests: 7\r\n\r\n{}",
                    reply.status,
                    reply.body.len(),
                    reply.body
                );
                let _ = socket.write_all(response.as_bytes());
            }
        });
        Self {
            origin,
            seen,
            stop,
            job: Some(job),
        }
    }
    fn config(&self, id: &str, model: &str) -> ProviderConfig {
        ProviderConfig {
            id: id.into(),
            name: id.into(),
            base_url: self.origin.clone(),
            api_key: "owned-fixture-key".into(),
            model: model.into(),
            ..Default::default()
        }
    }
    fn options(&self, kind: &str) -> CompletionOptions {
        CompletionOptions {
            session: "opaque-chat".into(),
            route: Some(
                json!({"kind":kind,"baseUrl":format!("{}/route/v1",self.origin),"reasoningField":"thoughts"}),
            ),
            thinking: Some("levels".into()),
            effort: Some("high".into()),
            max_tokens: Some(100),
            output_limit: Some(80),
            tools: vec![
                json!({"type":"function","function":{"name":"read","description":"owned","parameters":{"type":"object","additionalProperties":false,"properties":{"name":{"type":["null","string"]}}}}}),
            ],
            ..Default::default()
        }
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.job.take().unwrap().join().unwrap();
    }
}
fn sse(events: &[Value], done: bool) -> String {
    let mut out = events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect::<String>();
    if done {
        out.push_str("data: [DONE]\n\n");
    }
    out
}
fn messages() -> Vec<Value> {
    vec![json!({"role":"user","content":"hello"})]
}
fn native(server: &Server, id: &str, model: &str, kind: &str) -> Value {
    providers::complete_with_options(
        &server.config(id, model),
        &messages(),
        "system",
        &server.options(kind),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap()
}
#[test]
fn four_routes_carry_named_session_and_auth_without_paid_fallbacks() {
    let chat = Server::new(vec![Reply::ok(sse(
        &[
            json!({"choices":[{"delta":{"content":"chat","thoughts":"reason","tool_calls":[{"index":0,"id":"t","function":{"name":"read","arguments":"{}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":4,"completion_tokens":2,"prompt_tokens_details":{"cached_tokens":1}}}),
        ],
        true,
    ))]);
    let result = native(&chat, "opencode-go", "qwen-paid", "chat-completions");
    assert_eq!(result["content"], "chat");
    assert_eq!(result["native"]["provider"], "opencode-go");
    assert_eq!(result["usage"]["cached_tokens"], 1);
    assert!(result.get("rateLimits").is_none());
    let seen = chat.seen.lock().unwrap();
    assert_eq!(seen[0]["path"], "/route/v1/chat/completions");
    assert_eq!(seen[0]["body"]["max_tokens"], 80);
    drop(seen);
    let gemini = Server::new(vec![Reply::ok(sse(
        &[
            json!({"candidates":[{"content":{"parts":[{"text":"hidden","thought":true,"thoughtSignature":"signature"},{"text":"gemini"},{"functionCall":{"name":"read","args":{"name":"x"}}}]},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":2,"thoughtsTokenCount":3}}),
        ],
        false,
    ))]);
    let result = native(&gemini, "opencode", "gemini paid/é", "generate-content");
    assert_eq!(result["content"], "gemini");
    assert_eq!(result["reasoning"], "hidden");
    assert_eq!(result["finishReason"], "tool_calls");
    assert_eq!(result["usage"]["completion_tokens"], 5);
    assert_eq!(
        result["native"]["parts"][0]["thoughtSignature"],
        "signature"
    );
    let seen = gemini.seen.lock().unwrap();
    assert_eq!(
        seen[0]["path"],
        "/route/v1/models/gemini%20paid%2F%C3%A9:streamGenerateContent?alt=sse"
    );
    assert!(seen[0]["headers"].get("authorization").is_none());
    assert_eq!(seen[0]["headers"]["x-goog-api-key"], "owned-fixture-key");
    assert!(
        seen[0]["body"]["tools"][0]["functionDeclarations"][0]["parameters"]
            .get("additionalProperties")
            .is_none()
    );
    drop(seen);
    let anthropic = Server::new(vec![Reply::ok(format!(
        "event: message_start\ndata: {}\n\nevent: content_block_start\ndata: {}\n\nevent: content_block_delta\ndata: {}\n\nevent: message_delta\ndata: {}\n\nevent: message_stop\ndata: {{\"type\":\"message_stop\"}}\n\n",
        json!({"type":"message_start","message":{"usage":{"input_tokens":3,"output_tokens":1}}}),
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"messages"}}),
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":1}})
    ))]);
    assert_eq!(
        native(&anthropic, "opencode-go", "claude-paid", "messages")["content"],
        "messages"
    );
    let seen = anthropic.seen.lock().unwrap();
    assert_eq!(seen[0]["path"], "/route/v1/messages");
    assert!(seen[0]["body"].get("fallbacks").is_none());
    assert_eq!(seen[0]["headers"]["x-api-key"], "owned-fixture-key");
    drop(seen);
    let responses = Server::new(vec![Reply::ok(format!(
        "event: response.output_text.delta\ndata: {{\"type\":\"response.output_text.delta\",\"delta\":\"responses\"}}\n\nevent: response.completed\ndata: {}\n\n",
        json!({"type":"response.completed","response":{"status":"completed","output":[{"type":"message","role":"assistant","content":[{"type":"output_text","text":"responses"}]}],"usage":{"input_tokens":3,"output_tokens":2}}})
    ))]);
    let result = native(&responses, "opencode", "gpt-paid", "responses");
    assert_eq!(result["content"], "responses");
    assert_eq!(result["rateLimits"]["requests"]["left"], 7);
    for server in [&chat, &gemini, &anthropic, &responses] {
        let seen = server.seen.lock().unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0]["headers"]["x-opencode-session"], "opaque-chat");
        assert!(
            seen[0]["headers"]["user-agent"]
                .as_str()
                .unwrap()
                .starts_with("OpenGhost/1.6.2 (")
        );
    }
}

#[test]
fn catalogue_verifies_404_only_then_public_metadata_and_cached_route() {
    let model = json!({"id":"paid","type":"chat","canonical_id":"deepseek/paid","cost":{"text":{"input":{"price":2},"output":{"price":4}}},"api":{"chat-completions":{"base_url":"REPLACE","compatibility":{"reasoning_field":"thoughts"}}}});
    let server = Server::new(vec![Reply::ok(sse(
        &[json!({"choices":[{"delta":{"content":"cached"},"finish_reason":"stop"}]})],
        true,
    ))]);
    let mut model = model;
    model["api"]["chat-completions"]["base_url"] =
        json!(format!("{}/advertised/v1", server.origin));
    let catalog=Server::new(vec![Reply::error(404,"old"),Reply::error(404,"old"),Reply::ok("{}"),Reply::ok(json!({"data":[model.clone(),{"id":"excluded-free","type":"chat"},{"id":"embed","type":"embedding"}]}).to_string())]);
    let result = opencode::models(
        &catalog.config("opencode-go", "paid"),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0]["group"], "DeepSeek");
    assert!(result[0].get("price").is_none());
    assert_eq!(result[0]["route"]["reasoningField"], "thoughts");
    let seen = catalog.seen.lock().unwrap();
    assert_eq!(
        seen.iter()
            .map(|row| row["path"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec![
            "/inference/go/v1/usage",
            "/zen/go/v1/usage",
            "/console/api/v1/models",
            "/inference/go/v1/models"
        ]
    );
    for row in &seen[..3] {
        assert_eq!(row["headers"]["authorization"], "Bearer owned-fixture-key");
    }
    assert!(seen[3]["headers"].get("authorization").is_none());
    drop(seen);
    let cached = providers::complete_with_options(
        &catalog.config("opencode-go", "paid"),
        &messages(),
        "",
        &CompletionOptions {
            session: "cached-session".into(),
            ..Default::default()
        },
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(cached["content"], "cached");
    assert_eq!(
        server.seen.lock().unwrap()[0]["path"],
        "/advertised/v1/chat/completions"
    );
    assert_eq!(catalog.seen.lock().unwrap().len(), 4);
    let reject = Server::new(vec![Reply::error(403, "subscription required")]);
    assert!(
        opencode::models(&reject.config("opencode-go", ""), &AtomicBool::new(false))
            .unwrap_err()
            .to_string()
            .contains("403")
    );
    assert_eq!(reject.seen.lock().unwrap().len(), 1);
}

#[test]
fn cancel_stalled_headers_and_incomplete_stream_never_replays() {
    let server = Arc::new(Server::new(vec![Reply {
        status: 200,
        body: String::new(),
        stall: 1,
    }]));
    let cancel = Arc::new(AtomicBool::new(false));
    let owned = server.clone();
    let flag = cancel.clone();
    let job = thread::spawn(move || {
        opencode::complete_with_options(
            &owned.config("opencode", "stalled"),
            &messages(),
            "",
            &owned.options("chat-completions"),
            &opencode::Options {
                timeout: Duration::from_secs(30),
                ..Default::default()
            },
            |_| {},
            &flag,
        )
    });
    let start = Instant::now();
    while server.seen.lock().unwrap().is_empty() {
        assert!(start.elapsed() < Duration::from_secs(2));
        thread::sleep(Duration::from_millis(5));
    }
    cancel.store(true, Ordering::Release);
    assert!(
        job.join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(server.seen.lock().unwrap().len(), 1);
    let broken = Server::new(vec![Reply::ok(sse(
        &[json!({"choices":[{"delta":{"content":"partial"}}]})],
        false,
    ))]);
    let result = providers::complete_with_options(
        &broken.config("opencode", "broken"),
        &messages(),
        "",
        &broken.options("chat-completions"),
        |_| {},
        &AtomicBool::new(false),
    );
    assert!(result.unwrap_err().to_string().contains("disconnected"));
    assert_eq!(broken.seen.lock().unwrap().len(), 1);
}

#[test]
fn original_stream_state_and_compatibility_requests_match() {
    let mut cases = Vec::new();
    let mut actual = Vec::new();
    for gemini in [false, true] {
        for finish in ["stop", "length", "content_filter", "unknown"] {
            let events = if gemini {
                vec![
                    json!({"candidates":[{"content":{"parts":[{"text":"think","thought":true},{"text":"ing","thought":true},{"text":"answer"},{"functionCall":{"name":"read","args":{"a":1}}}]},"finishReason":match finish{"length"=>"MAX_TOKENS","content_filter"=>"SAFETY","unknown"=>"UNKNOWN",_=>"STOP"}}],"usageMetadata":{"promptTokenCount":3,"candidatesTokenCount":4,"thoughtsTokenCount":2}}),
                ]
            } else {
                vec![
                    json!({"choices":[{"delta":{"thoughts":"thinking","content":"answer","tool_calls":[{"id":"t","function":{"name":"re","arguments":"{"}}]}}]}),
                    json!({"choices":[{"delta":{"tool_calls":[{"function":{"name":"ad","arguments":"}"}}]},"finish_reason":finish}],"usage":{"prompt_tokens":3,"completion_tokens":6,"prompt_cache_hit_tokens":1}}),
                ]
            };
            let payload = sse(&events, true);
            let kind = if gemini {
                "generate-content"
            } else {
                "chat-completions"
            };
            let server = Server::new(vec![Reply::ok(payload.clone())]);
            let mut options = server.options(kind);
            options.session = "oracle-session".into();
            let result = providers::complete_with_options(
                &server.config("opencode", "oracle"),
                &messages(),
                "system",
                &options,
                |_| {},
                &AtomicBool::new(false),
            )
            .unwrap();
            let bodies = server
                .seen
                .lock()
                .unwrap()
                .iter()
                .map(|row| row["body"].clone())
                .collect::<Vec<_>>();
            actual.push(json!({"result":result,"bodies":bodies}));
            cases.push(json!({"kind":"stream","request":{"provider":"opencode","key":"fixture","model":"oracle","session":"oracle-session","route":{"kind":kind,"baseUrl":"http://fixture.invalid/route/v1","reasoningField":"thoughts"},"messages":[{"role":"system","content":"system"},{"role":"user","content":"hello"}],"tools":options.tools,"thinking":"levels","effort":"high","maxTokens":100,"output":80,"vision":true},"replies":[{"body":payload}]}));
        }
    }
    let fixture = std::env::temp_dir().join(format!(
        "scoria-opencode-stream-{}.json",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&fixture, serde_json::to_vec(&cases).unwrap()).unwrap();
    let output = Command::new("node")
        .arg("tests/support/opencode.cjs")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&fixture)
        .output()
        .unwrap();
    std::fs::remove_file(fixture).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(*actual, expected, "source stream case {index}");
    }
}

#[test]
fn pre_stream_parameter_refusals_match_source_and_only_last_drop_is_cached() {
    let payload = sse(
        &[json!({"choices":[{"delta":{"content":"accepted"},"finish_reason":"stop"}]})],
        true,
    );
    let server = Server::new(vec![
        Reply::error(400, "stream_options include_usage unsupported"),
        Reply::error(400, "reasoning effort unsupported"),
        Reply::ok(payload.clone()),
        Reply::ok(payload.clone()),
    ]);
    let config = server.config("opencode", "compatibility");
    let options = server.options("chat-completions");
    for _ in 0..2 {
        providers::complete_with_options(
            &config,
            &messages(),
            "system",
            &options,
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
    }
    let bodies = server
        .seen
        .lock()
        .unwrap()
        .iter()
        .map(|row| row["body"].clone())
        .collect::<Vec<_>>();
    assert!(bodies[0].get("stream_options").is_some());
    assert!(bodies[0].get("reasoning_effort").is_some());
    assert!(bodies[1].get("stream_options").is_none());
    assert!(bodies[1].get("reasoning_effort").is_some());
    assert!(bodies[2].get("reasoning_effort").is_none());
    assert!(bodies[2].get("stream_options").is_none());
    // desktop/opencode.js374 remembers the last omitted parameter, not both.
    assert!(bodies[3].get("stream_options").is_some());
    assert!(bodies[3].get("reasoning_effort").is_none());
    let case = json!({"kind":"stream","request":{"provider":"opencode","key":"fixture","model":"compatibility","route":{"kind":"chat-completions","baseUrl":"http://fixture.invalid/route/v1","reasoningField":"thoughts"},"messages":[{"role":"system","content":"system"},{"role":"user","content":"hello"}],"tools":options.tools,"thinking":"levels","effort":"high","maxTokens":100,"output":80,"vision":true},"replies":[{"status":400,"body":json!({"error":{"message":"stream_options include_usage unsupported"}}).to_string()},{"status":400,"body":json!({"error":{"message":"reasoning effort unsupported"}}).to_string()},{"body":payload}]});
    let fixture = std::env::temp_dir().join(format!(
        "scoria-opencode-compat-{}.json",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&fixture, json!([case]).to_string()).unwrap();
    let output = Command::new("node")
        .arg("tests/support/opencode.cjs")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&fixture)
        .output()
        .unwrap();
    std::fs::remove_file(fixture).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json!(&bodies[..3]), expected[0]["bodies"]);
    let isolated = Server::new(vec![Reply::ok(payload)]);
    native(&isolated, "opencode", "compatibility", "chat-completions");
    assert_eq!(isolated.seen.lock().unwrap().len(), 1);
    assert!(
        isolated.seen.lock().unwrap()[0]["body"]
            .get("reasoning_effort")
            .is_some()
    );
    let gemini_payload = sse(
        &[
            json!({"candidates":[{"content":{"parts":[{"text":"accepted"}]},"finishReason":"STOP"}]}),
        ],
        false,
    );
    let gemini = Server::new(vec![
        Reply::error(400, "thinking unsupported"),
        Reply::ok(gemini_payload.clone()),
        Reply::ok(gemini_payload),
    ]);
    for _ in 0..2 {
        native(
            &gemini,
            "opencode-go",
            "gemini-compatibility",
            "generate-content",
        );
    }
    let seen = gemini.seen.lock().unwrap();
    assert!(
        seen[0]["body"]
            .pointer("/generationConfig/thinkingConfig")
            .is_some()
    );
    assert!(
        seen[1]["body"]
            .pointer("/generationConfig/thinkingConfig")
            .is_none()
    );
    assert!(
        seen[2]["body"]
            .pointer("/generationConfig/thinkingConfig")
            .is_none()
    );
}

#[test]
fn all_routes_cancel_accepted_but_silent_body_without_replaying() {
    for kind in [
        "messages",
        "responses",
        "chat-completions",
        "generate-content",
    ] {
        let server = Arc::new(Server::new(vec![Reply {
            status: 200,
            body: String::new(),
            stall: 2,
        }]));
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let owned = server.clone();
        let options = server.options(kind);
        let job = thread::spawn(move || {
            opencode::complete_with_options(
                &owned.config("opencode", "cancel-all"),
                &messages(),
                "",
                &options,
                &opencode::Options {
                    timeout: Duration::from_secs(30),
                    ..Default::default()
                },
                |_| {},
                &flag,
            )
        });
        let start = Instant::now();
        while server.seen.lock().unwrap().is_empty() {
            assert!(start.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(5));
        }
        cancel.store(true, Ordering::Release);
        let error = job.join().unwrap().unwrap_err().to_string();
        assert!(
            error == "Aborted" || error.contains("cancelled"),
            "{kind}: {error}"
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        assert_eq!(server.seen.lock().unwrap().len(), 1);
    }
}

#[test]
fn unavailable_catalogue_uses_source_family_routes_and_migrates_legacy_origin() {
    for (provider, model, path, body) in [
        (
            "opencode",
            "qwen-removed",
            "/inference/openai/v1/chat/completions",
            sse(
                &[json!({"choices":[{"delta":{"content":"fallback"},"finish_reason":"stop"}]})],
                true,
            ),
        ),
        (
            "opencode-go",
            "gemini-removed",
            "/inference/go/google/v1beta/models/gemini-removed:streamGenerateContent?alt=sse",
            sse(
                &[
                    json!({"candidates":[{"content":{"parts":[{"text":"fallback"}]},"finishReason":"STOP"}]}),
                ],
                false,
            ),
        ),
    ] {
        let server = Server::new(vec![
            Reply::error(404, "catalogue unavailable"),
            Reply::ok(body),
        ]);
        let mut config = server.config(provider, model);
        config.base_url = format!("{}/zen/go/v1", server.origin);
        let result = providers::complete_with_options(
            &config,
            &messages(),
            "",
            &CompletionOptions {
                session: "fallback-session".into(),
                ..Default::default()
            },
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result["content"], "fallback");
        let seen = server.seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1]["path"], path);
        assert_eq!(seen[1]["headers"]["x-opencode-session"], "fallback-session");
        assert!(seen[0]["headers"].get("authorization").is_none());
    }
}
