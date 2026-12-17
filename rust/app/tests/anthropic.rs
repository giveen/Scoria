use scoria::{
    anthropic::{self, AnthropicError, AnthropicOptions},
    providers::ProviderConfig,
};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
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
    delay_headers: Duration,
    delay_body: Duration,
}
impl Reply {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            body: value.to_string(),
            delay_headers: Duration::ZERO,
            delay_body: Duration::ZERO,
        }
    }
    fn sse(body: String) -> Self {
        Self {
            status: 200,
            body,
            delay_headers: Duration::ZERO,
            delay_body: Duration::ZERO,
        }
    }
}
struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new(mut reply: impl FnMut(&Value) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let join = thread::spawn(move || {
            while !flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let mut buffer = [0; 4096];
                        let mut end = None;
                        loop {
                            match socket.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(n) => {
                                    bytes.extend_from_slice(&buffer[..n]);
                                    if let Some(at) =
                                        bytes.windows(4).position(|part| part == b"\r\n\r\n")
                                    {
                                        let raw = String::from_utf8_lossy(&bytes[..at]);
                                        let length = raw
                                            .lines()
                                            .find_map(|line| {
                                                line.to_ascii_lowercase()
                                                    .strip_prefix("content-length:")
                                                    .and_then(|value| {
                                                        value.trim().parse::<usize>().ok()
                                                    })
                                            })
                                            .unwrap_or(0);
                                        if bytes.len() >= at + 4 + length {
                                            end = Some(at);
                                            break;
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let Some(at) = end else {
                            continue;
                        };
                        let raw = String::from_utf8_lossy(&bytes[..at]);
                        let path = raw
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("");
                        let headers = raw
                            .lines()
                            .skip(1)
                            .filter_map(|line| line.split_once(':'))
                            .map(|(name, value)| (name.to_ascii_lowercase(), json!(value.trim())))
                            .collect::<serde_json::Map<_, _>>();
                        let request = json!({"path":path,"headers":headers,"body":serde_json::from_slice::<Value>(&bytes[at+4..]).unwrap_or(Value::Null)});
                        seen.lock().unwrap().push(request.clone());
                        let response = reply(&request);
                        thread::sleep(response.delay_headers);
                        let content_type = if response.body.starts_with("event:")
                            || response.body.starts_with("data:")
                        {
                            "text/event-stream"
                        } else {
                            "application/json"
                        };
                        let headers = format!(
                            "HTTP/1.1 {} Fixture\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            response.status,
                            response.body.len()
                        );
                        if socket.write_all(headers.as_bytes()).is_ok() {
                            thread::sleep(response.delay_body);
                            let _ = socket.write_all(response.body.as_bytes());
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            url,
            requests,
            stop,
            join: Some(join),
        }
    }
    fn config(&self) -> ProviderConfig {
        ProviderConfig {
            id: "anthropic".into(),
            name: "Fixture".into(),
            base_url: self.url.clone(),
            api_key: "fixture-only".into(),
            model: format!("claude-fixture-{}", uuid::Uuid::new_v4()),
            kind: "anthropic".into(),
        }
    }
    fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}
fn event(value: Value) -> String {
    format!(
        "event: {}\r\ndata: {value}\r\n\r\n",
        value["type"].as_str().unwrap_or("event")
    )
}
fn start() -> String {
    event(
        json!({"type":"message_start","message":{"id":"fixture-message","type":"message","role":"assistant","model":"claude-fixture","content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":10,"output_tokens":0,"cache_read_input_tokens":3,"cache_creation_input_tokens":2}}}),
    )
}
fn block(index: u64, block: Value, deltas: Vec<Value>) -> String {
    let mut text = event(json!({"type":"content_block_start","index":index,"content_block":block}));
    for delta in deltas {
        text.push_str(&event(
            json!({"type":"content_block_delta","index":index,"delta":delta}),
        ));
    }
    text.push_str(&event(json!({"type":"content_block_stop","index":index})));
    text
}
fn finish(reason: &str) -> String {
    event(
        json!({"type":"message_delta","delta":{"stop_reason":reason,"stop_sequence":null},"usage":{"output_tokens":5,"speed":"fast"}}),
    ) + &event(json!({"type":"message_stop"}))
}
fn answer() -> String {
    start()
        + &block(
            0,
            json!({"type":"text","text":""}),
            vec![json!({"type":"text_delta","text":"Hello 火山 🦆"})],
        )
        + &finish("end_turn")
}
fn run(config: &ProviderConfig, options: &AnthropicOptions) -> anyhow::Result<Value> {
    anthropic::complete(
        config,
        &[json!({"role":"user","content":"Hello"})],
        "System",
        options,
        |_| {},
        &AtomicBool::new(false),
    )
}
fn source(mode: &str, payload: Value) -> Value {
    let script = "let s='';process.stdin.on('data',b=>s+=b);process.stdin.on('end',async()=>{try{const x=JSON.parse(s),m=require(process.argv[1]);let result;if(x.mode==='convert')result=m.convert(x.messages,x.vision);else if(x.mode==='build')result=m.build(x.request,x.quiet);else if(x.mode==='describe')result=m.describe(x.model);else if(x.mode==='fast')result=m.fastOf(x.model,Date.parse(x.now));else{const events=[];result={result:await m.stream(x.request,{baseURL:x.baseURL,onEvent:e=>events.push(e)}),events};}process.stdout.write(JSON.stringify(result));}catch(e){process.stderr.write(e.stack||String(e));process.exit(1)}});";
    let module = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../desktop/anthropic.js");
    let mut child = Command::new("node")
        .args(["-e", script, &module.to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut payload = payload;
    payload["mode"] = json!(mode);
    child
        .stdin
        .take()
        .unwrap()
        .write_all(payload.to_string().as_bytes())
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
fn model_metadata_and_fast_versions_match_the_original() {
    for model in [
        json!({"id":"claude-opus-5-5","display_name":"Opus","max_input_tokens":1000000,"max_tokens":128000,"capabilities":{"effort":{"low":{"supported":true},"high":{"supported":true},"max":{"supported":true}},"thinking":{"types":{"adaptive":{"supported":true}}},"image_input":{"supported":true}}}),
        json!({"id":"budget-fixture","capabilities":{"thinking":{"types":{"enabled":{"supported":true}}}}}),
        json!({"id":"unknown-fixture"}),
    ] {
        assert_eq!(
            anthropic::describe_model(&model).unwrap(),
            source("describe", json!({"model":model}))
        );
    }
    for (id, now) in [
        ("claude-opus-5-5", "2026-12-16T00:00:00Z"),
        ("claude-opus-5-20260801", "2026-12-16T00:00:00Z"),
        ("claude-opus-4-8", "2026-11-29T23:59:59Z"),
        ("claude-opus-4-8", "2026-11-30T00:00:00Z"),
        ("claude-opus-5-other", "2026-12-16T00:00:00Z"),
    ] {
        let at = chrono::DateTime::parse_from_rfc3339(now)
            .unwrap()
            .with_timezone(&chrono::Utc);
        assert_eq!(
            anthropic::fast_capability(id, at),
            source("fast", json!({"model":{"id":id},"now":now}))
        );
    }
}

#[test]
fn conversion_cache_marks_and_thinking_requests_match_the_original() {
    let messages = json!([{"role":"system","content":"Shared system"},{"role":"system","content":"Private system"},{"role":"user","content":"Question"},{"role":"assistant","content":"Working","tool_calls":[{"id":"call1","function":{"name":"read_file","arguments":"{\"path\":\"a\"}"}}]},{"role":"tool","tool_call_id":"call1","content":"Result","cache":true},{"role":"user","content":[{"type":"text","text":"Next"},{"type":"image_url","image_url":{"url":"data:image/png;base64,aGVsbG8="}},{"type":"image_url","image_url":{"url":"https://example.invalid/image.png"}}]},{"role":"assistant","native":{"provider":"anthropic","content":[{"type":"thinking","thinking":"Kept","signature":"signed"},{"type":"text","text":"Native answer"}]},"cache":true}]);
    for vision in [false, true] {
        assert_eq!(
            anthropic::convert_messages(messages.as_array().unwrap(), "", vision, false).unwrap(),
            source("convert", json!({"messages":messages,"vision":vision}))
        );
    }
    let config = ProviderConfig {
        model: "fixture".into(),
        ..ProviderConfig::default()
    };
    for (thinking, effort, max, quiet, once, aside) in [
        ("adaptive", "none", 64000, true, false, false),
        ("adaptive", "none", 64000, false, false, false),
        ("adaptive", "max", 64000, true, false, true),
        ("budget", "high", 8192, true, false, false),
        ("budget", "low", 1500, true, true, false),
        ("none", "none", 64000, true, false, false),
    ] {
        let options = AnthropicOptions {
            thinking: thinking.into(),
            effort: effort.into(),
            max_tokens: Some(max),
            once,
            aside,
            tools: vec![
                json!({"type":"function","function":{"name":"read_file","description":"Read a file","parameters":{"type":"object"}}}),
            ],
            ..AnthropicOptions::default()
        };
        let request = json!({"model":"fixture","messages":messages,"thinking":thinking,"effort":effort,"maxTokens":max,"once":once,"aside":aside,"tools":options.tools});
        assert_eq!(
            anthropic::build_request(&config, messages.as_array().unwrap(), "", &options, quiet)
                .unwrap(),
            source("build", json!({"request":request,"quiet":quiet})),
            "{thinking}/{effort}/{max}"
        );
    }
}

#[test]
fn actual_http_stream_native_blocks_usage_and_events_match_the_original_sdk() {
    let body = start()
        + &block(
            0,
            json!({"type":"thinking","thinking":"","signature":""}),
            vec![
                json!({"type":"thinking_delta","thinking":"Reasoning"}),
                json!({"type":"signature_delta","signature":"old"}),
                json!({"type":"signature_delta","signature":"final-signature"}),
            ],
        )
        + &block(
            1,
            json!({"type":"text","text":""}),
            vec![json!({"type":"text_delta","text":"One 火山"})],
        )
        + &block(
            2,
            json!({"type":"text","text":""}),
            vec![json!({"type":"text_delta","text":"Two 🦆"})],
        )
        + &block(
            3,
            json!({"type":"tool_use","id":"call1","name":"read_file","input":{}}),
            vec![
                json!({"type":"input_json_delta","partial_json":"{\"path\":"}),
                json!({"type":"input_json_delta","partial_json":"\"a.txt\"}"}),
            ],
        )
        + &finish("tool_use");
    let server = Server::new(move |_| Reply::sse(body.clone()));
    let config = server.config();
    let mut events = Vec::new();
    let result = anthropic::complete(
        &config,
        &[json!({"role":"user","content":"Hello"})],
        "",
        &AnthropicOptions::default(),
        |event| events.push(event),
        &AtomicBool::new(false),
    )
    .unwrap();
    let original = source(
        "stream",
        json!({"baseURL":server.url,"request":{"key":"fixture-only","model":config.model,"messages":[{"role":"user","content":"Hello"}]}}),
    );
    assert_eq!(result, original["result"]);
    assert_eq!(json!(events), original["events"]);
    assert_eq!(result["content"], "One 火山\n\nTwo 🦆");
    assert_eq!(
        result["native"]["content"][0]["signature"],
        "final-signature"
    );
    assert_eq!(result["usage"]["prompt_tokens"], 15);
    let request = &server.requests()[0];
    assert_eq!(request["path"], "/v1/messages");
    assert_eq!(request["headers"]["x-api-key"], "fixture-only");
    assert_eq!(request["headers"]["anthropic-version"], "2023-06-01");
    assert!(
        request["headers"]["anthropic-beta"]
            .as_str()
            .unwrap()
            .contains("server-side-fallback-2026-07-01")
    );
}

#[test]
fn truncated_or_refused_tool_json_is_never_executable_or_echoed() {
    for (stop, finish) in [("max_tokens", "length"), ("refusal", "content_filter")] {
        let body = start()
            + &block(
                0,
                json!({"type":"tool_use","id":"cut","name":"write_file","input":{}}),
                vec![json!({"type":"input_json_delta","partial_json":"{\"unfinished\":"})],
            )
            + &finish_event(stop);
        let server = Server::new(move |_| Reply::sse(body.clone()));
        let result = run(&server.config(), &AnthropicOptions::default()).unwrap();
        assert_eq!(result["finishReason"], finish);
        assert_eq!(result["toolCalls"], json!([]));
        assert_eq!(result["native"]["content"], json!([]));
    }
}
fn finish_event(reason: &str) -> String {
    finish(reason)
}

#[test]
fn quiet_refusal_learns_only_after_a_successful_standard_speed_retry() {
    let mut n = 0;
    let server = Server::new(move |_| {
        n += 1;
        match n {
            1 => Reply::json(
                400,
                json!({"error":{"type":"invalid_request_error","message":"fallback not supported"}}),
            ),
            2 => Reply::json(
                400,
                json!({"error":{"type":"invalid_request_error","message":"thinking cannot be disabled"}}),
            ),
            _ => Reply::sse(answer()),
        }
    });
    let config = server.config();
    let options = AnthropicOptions {
        thinking: "adaptive".into(),
        effort: "none".into(),
        ..AnthropicOptions::default()
    };
    let result = run(&config, &options).unwrap();
    assert_eq!(result["stale"], true);
    run(&config, &options).unwrap();
    let requests = server.requests();
    assert_eq!(requests[0]["body"]["thinking"]["type"], "disabled");
    assert!(requests[1]["body"].get("fallbacks").is_none());
    assert_eq!(requests[2]["body"]["thinking"]["type"], "adaptive");
    assert_eq!(requests[2]["body"]["output_config"]["effort"], "low");
    assert_eq!(requests[3]["body"]["thinking"]["type"], "adaptive");
    let described=anthropic::describe_model(&json!({"id":config.model,"capabilities":{"thinking":{"types":{"adaptive":{"supported":true}}},"effort":{"high":{"supported":true}}}})).unwrap();
    assert_eq!(described["efforts"], json!(["high"]));
}

#[test]
fn fast_errors_never_disable_quiet_and_fast_beta_is_exact() {
    let server = Server::new(|_| {
        Reply::json(
            400,
            json!({"error":{"type":"invalid_request_error","message":"fast speed is unavailable"}}),
        )
    });
    let config = server.config();
    let options = AnthropicOptions {
        thinking: "adaptive".into(),
        effort: "none".into(),
        fast: true,
        speed: "fast".into(),
        fast_beta: "fast-mode-2026-02-01".into(),
        ..AnthropicOptions::default()
    };
    let error = run(&config, &options).unwrap_err();
    assert_eq!(error.downcast_ref::<AnthropicError>().unwrap().status, 400);
    assert_eq!(server.requests().len(), 1);
    assert_eq!(server.requests()[0]["body"]["speed"], "fast");
    assert_eq!(
        server.requests()[0]["headers"]["anthropic-beta"],
        "server-side-fallback-2026-07-01,fast-mode-2026-02-01"
    );
    let described=anthropic::describe_model(&json!({"id":config.model,"capabilities":{"thinking":{"types":{"adaptive":{"supported":true}}}}})).unwrap();
    assert_eq!(described["efforts"][0], "none");
}

#[test]
fn fallback_refusal_in_fast_mode_can_drop_fallback_without_dropping_fast() {
    let mut first = true;
    let server = Server::new(move |_| {
        if first {
            first = false;
            Reply::json(
                400,
                json!({"error":{"type":"invalid_request_error","message":"fallback not supported"}}),
            )
        } else {
            Reply::sse(answer())
        }
    });
    let options = AnthropicOptions {
        fast: true,
        speed: "fast".into(),
        fast_beta: "fast-mode-2026-02-01".into(),
        ..AnthropicOptions::default()
    };
    run(&server.config(), &options).unwrap();
    let requests = server.requests();
    assert_eq!(requests[1]["body"]["speed"], "fast");
    assert!(requests[1]["body"].get("fallbacks").is_none());
    assert_eq!(
        requests[1]["headers"]["anthropic-beta"],
        "fast-mode-2026-02-01"
    );
}

#[test]
fn signed_block_rebound_strips_only_old_thinking_once() {
    let mut first = true;
    let server = Server::new(move |_| {
        if first {
            first = false;
            Reply::json(
                400,
                json!({"error":{"type":"invalid_request_error","message":"Signature is bound to a different conversation"}}),
            )
        } else {
            Reply::sse(answer())
        }
    });
    let messages = [
        json!({"role":"assistant","native":{"provider":"anthropic","content":[{"type":"thinking","thinking":"old","signature":"old-signature"},{"type":"redacted_thinking","data":"opaque"},{"type":"text","text":"Kept"},{"type":"tool_use","id":"call1","name":"read_file","input":{}}]}}),
        json!({"role":"tool","tool_call_id":"call1","content":"Result"}),
    ];
    anthropic::complete(
        &server.config(),
        &messages,
        "",
        &AnthropicOptions::default(),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = server.requests();
    assert_eq!(
        requests[0]["body"]["messages"][0]["content"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(
        requests[1]["body"]["messages"][0]["content"],
        json!([{"type":"text","text":"Kept"},{"type":"tool_use","id":"call1","name":"read_file","input":{}}])
    );
    assert_eq!(requests[1]["body"]["fallbacks"], "default");
}

#[test]
fn fallback_switch_echoes_only_prior_text_and_current_signed_blocks() {
    let body = start()
        + &block(
            0,
            json!({"type":"thinking","thinking":"old","signature":"old"}),
            vec![],
        )
        + &block(
            1,
            json!({"type":"text","text":""}),
            vec![json!({"type":"text_delta","text":"Before"})],
        )
        + &block(
            2,
            json!({"type":"tool_use","id":"old-call","name":"write_file","input":{}}),
            vec![json!({"type":"input_json_delta","partial_json":"{invalid"})],
        )
        + &block(3, json!({"type":"fallback","model":"other"}), vec![])
        + &block(
            4,
            json!({"type":"thinking","thinking":"new","signature":"new"}),
            vec![],
        )
        + &block(
            5,
            json!({"type":"text","text":""}),
            vec![json!({"type":"text_delta","text":"After"})],
        )
        + &finish("end_turn");
    let server = Server::new(move |_| Reply::sse(body.clone()));
    let result = run(&server.config(), &AnthropicOptions::default()).unwrap();
    assert_eq!(result["content"], "Before\n\nAfter");
    assert_eq!(result["reasoning"], "new");
    assert_eq!(result["toolCalls"], json!([]));
    let blocks = result["native"]["content"].as_array().unwrap();
    assert_eq!(blocks.len(), 3);
    assert!(blocks.iter().all(|block| block["type"] != "fallback"));
}

#[test]
fn model_catalogue_paginates_orders_and_retrieves_manual_names() {
    let server = Server::new(|request| {
        let path = request["path"].as_str().unwrap();
        if path.contains("after_id=") {
            Reply::json(
                200,
                json!({"data":[{"id":"new-model","display_name":"New","created_at":"2026-12-01T00:00:00Z","capabilities":{"thinking":{"types":{"adaptive":{"supported":true}}},"image_input":{"supported":true}}}],"has_more":false}),
            )
        } else if path.starts_with("/v1/models?") {
            Reply::json(
                200,
                json!({"data":[{"id":"old-model","created_at":"2025-01-01T00:00:00Z"}],"has_more":true,"last_id":"old-model"}),
            )
        } else if path == "/v1/models/manual-model" {
            Reply::json(200, json!({"id":"manual-model","max_input_tokens":500000}))
        } else {
            Reply::json(
                404,
                json!({"error":{"type":"not_found_error","message":"missing"}}),
            )
        }
    });
    let models = anthropic::models(
        &server.config(),
        &[
            "manual-model".into(),
            "missing-model".into(),
            "manual-model".into(),
        ],
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(models.len(), 4);
    assert_eq!(models[0]["api"], "new-model");
    assert_eq!(models[0]["thinking"], "adaptive");
    assert_eq!(models[1]["api"], "old-model");
    assert_eq!(models[2]["context"], 500000);
    assert_eq!(models[3]["api"], "missing-model");
    assert_eq!(models[3]["vision"], false);
    assert_eq!(server.requests().len(), 4);
}

#[test]
fn failed_auth_and_started_stream_errors_never_retry_or_learn() {
    for status in [401, 403, 408, 409, 429, 500] {
        let server = Server::new(move |_| {
            Reply::json(
                status,
                json!({"error":{"type":"fixture_error","message":"fixture failure"}}),
            )
        });
        let error = run(&server.config(), &AnthropicOptions::default()).unwrap_err();
        let error = error.downcast_ref::<AnthropicError>().unwrap();
        assert_eq!(error.status, status);
        assert_eq!(error.code, "fixture_error");
        assert_eq!(server.requests().len(), 1);
    }
    let server = Server::new(|_| {
        Reply::sse(
            start()
                + &event(
                    json!({"type":"error","error":{"type":"overloaded_error","message":"busy"}}),
                ),
        )
    });
    let error = run(&server.config(), &AnthropicOptions::default()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<AnthropicError>().unwrap().code,
        "overloaded_error"
    );
    assert_eq!(server.requests().len(), 1);
    let server = Server::new(|_| Reply::sse(start()));
    assert_eq!(
        run(&server.config(), &AnthropicOptions::default())
            .unwrap_err()
            .downcast_ref::<AnthropicError>()
            .unwrap()
            .code,
        "network"
    );
}

#[test]
fn stalled_headers_and_body_cancel_without_waiting_for_http_timeout() {
    for headers in [false, true] {
        let server = Server::new(move |_| {
            let mut reply = Reply::sse(answer());
            if headers {
                reply.delay_headers = Duration::from_millis(600);
            } else {
                reply.delay_body = Duration::from_millis(600);
            }
            reply
        });
        let flag = Arc::new(AtomicBool::new(false));
        let cancel = flag.clone();
        let trigger = thread::spawn(move || {
            thread::sleep(Duration::from_millis(80));
            cancel.store(true, Ordering::Release);
        });
        let started = Instant::now();
        let error = anthropic::complete(
            &server.config(),
            &[],
            "",
            &AnthropicOptions::default(),
            |_| {},
            &flag,
        )
        .unwrap_err();
        assert!(error.downcast_ref::<AnthropicError>().unwrap().aborted);
        assert!(started.elapsed() < Duration::from_millis(400));
        trigger.join().unwrap();
    }
}

#[test]
fn admin_account_cost_report_and_denied_regular_keys_match_reference() {
    let server = Server::new(|_| {
        Reply::json(
            200,
            json!({"data":[{"cost":1.5},{"nested":{"amount":2.5}}]}),
        )
    });
    assert_eq!(
        anthropic::account(&server.config(), &AtomicBool::new(false)).unwrap(),
        Some(json!({"spent30":4.0}))
    );
    assert!(
        server.requests()[0]["path"]
            .as_str()
            .unwrap()
            .starts_with("/v1/organizations/costs_report?start_date=")
    );
    let server = Server::new(|_| {
        Reply::json(
            403,
            json!({"error":{"type":"permission_error","message":"admin key required"}}),
        )
    });
    assert!(
        anthropic::account(&server.config(), &AtomicBool::new(false))
            .unwrap()
            .is_none()
    );
}

#[test]
fn provider_dispatch_uses_native_anthropic_selected_thinking_and_content_deltas() {
    let server = Server::new(|_| Reply::sse(answer()));
    let config = server.config();
    let mut content = String::new();
    let result = scoria::providers::complete_with_options(
        &config,
        &[json!({"role":"user","content":"Selected effort"})],
        "System",
        &scoria::providers::CompletionOptions {
            thinking: Some("adaptive".into()),
            effort: Some("high".into()),
            max_tokens: Some(2048),
            output_limit: Some(1024),
            ..Default::default()
        },
        |delta| content.push_str(&delta),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(content, "Hello 火山 🦆");
    assert_eq!(result["content"], content);
    let request = &server.requests()[0];
    assert_eq!(request["path"], "/v1/messages");
    assert_eq!(
        request["body"]["thinking"],
        json!({"type":"adaptive","display":"summarized"})
    );
    assert_eq!(request["body"]["output_config"]["effort"], "high");
    assert_eq!(request["body"]["max_tokens"], 1024);
}
