use scoria::{
    providers::ProviderConfig,
    responses::{self, ChatGptCredentials, ModelCatalogOptions, ResponsesError, ResponsesOptions},
};
use serde_json::{Value, json};
use std::{
    fs,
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

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    chunks: Vec<(Duration, Vec<u8>)>,
    delay: Duration,
}
impl Reply {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            chunks: vec![(Duration::ZERO, value.to_string().into_bytes())],
            delay: Duration::ZERO,
        }
    }
    fn sse(body: String) -> Self {
        Self {
            status: 200,
            headers: vec![("content-type".into(), "text/event-stream".into())],
            chunks: vec![(Duration::ZERO, body.into_bytes())],
            delay: Duration::ZERO,
        }
    }
}
struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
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
        let thread = thread::spawn(move || {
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
                                        let headers = String::from_utf8_lossy(&bytes[..at]);
                                        let length = headers
                                            .lines()
                                            .find_map(|line| {
                                                line.to_ascii_lowercase()
                                                    .strip_prefix("content-length:")
                                                    .and_then(|v| v.trim().parse::<usize>().ok())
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
                        let body = serde_json::from_slice::<Value>(&bytes[at + 4..])
                            .unwrap_or(Value::Null);
                        let request = json!({"path":path,"headers":headers,"body":body});
                        seen.lock().unwrap().push(request.clone());
                        let response = reply(&request);
                        thread::sleep(response.delay);
                        let length = response
                            .chunks
                            .iter()
                            .map(|(_, chunk)| chunk.len())
                            .sum::<usize>();
                        let mut headers = format!(
                            "HTTP/1.1 {} Fixture\r\nContent-Length: {length}\r\nConnection: close\r\n",
                            response.status
                        );
                        for (name, value) in response.headers {
                            headers.push_str(&format!("{name}: {value}\r\n"));
                        }
                        headers.push_str("\r\n");
                        if socket.write_all(headers.as_bytes()).is_ok() {
                            for (delay, chunk) in response.chunks {
                                thread::sleep(delay);
                                if socket.write_all(&chunk).is_err() {
                                    break;
                                }
                            }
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
            thread: Some(thread),
        }
    }
    fn config(&self) -> ProviderConfig {
        ProviderConfig {
            id: "openai".into(),
            name: "OpenAI fixture".into(),
            base_url: format!("{}/v1", self.url),
            api_key: "fixture-only".into(),
            model: "gpt-fixture".into(),
            kind: "responses".into(),
        }
    }
    fn requests(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
fn event(value: Value) -> String {
    format!(
        "event: {}\r\ndata: {value}\r\n\r\n",
        value["type"].as_str().unwrap_or("event")
    )
}
fn terminal() -> String {
    event(
        json!({"type":"response.completed","response":{"service_tier":"priority","usage":{"input_tokens":10,"output_tokens":4,"total_tokens":14,"input_tokens_details":{"cached_tokens":3,"cache_write_tokens":2}}}}),
    )
}
fn answer() -> String {
    event(json!({"type":"response.output_text.delta","item_id":"m1","delta":"Hello 火山"}))
        + &terminal()
}

#[test]
fn native_provider_dispatch_forwards_responses_options_and_content_deltas() {
    let server = Server::new(|_| Reply::sse(answer()));
    let mut streamed = String::new();
    let result = scoria::providers::complete_with_options(
        &server.config(),
        &[json!({"role":"user","content":"Hello"})],
        "System",
        &scoria::providers::CompletionOptions {
            effort: Some("high".into()),
            ..Default::default()
        },
        |delta| streamed.push_str(&delta),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(streamed, "Hello 火山");
    assert_eq!(result["content"], streamed);
    let request = &server.requests()[0];
    assert_eq!(request["path"], "/v1/responses");
    assert_eq!(request["body"]["reasoning"]["effort"], "high");
    assert_eq!(request["body"]["instructions"], "System");
}
fn run(server: &Server, options: &ResponsesOptions) -> anyhow::Result<Value> {
    responses::complete(
        &server.config(),
        &[json!({"role":"user","content":"Hello"})],
        "System",
        options,
        |_| {},
        &AtomicBool::new(false),
    )
}

#[test]
fn conversion_matches_the_original_openai_module() {
    let messages = json!([{"role":"system","content":[{"type":"text","text":"One"},{"type":"text","text":"Two"}]},{"role":"user","content":[{"type":"text","text":"Question 🦆"},{"type":"image_url","image_url":{"url":"data:image/png;base64,fixture"}}]},{"role":"assistant","content":"Answer","tool_calls":[{"id":"call1","function":{"name":"read_file","arguments":"{\"path\":\"a\"}"}}]},{"role":"tool","tool_call_id":"call1","content":"Output"},{"role":"assistant","content":"ignored rendered text","native":{"provider":"openai","items":[{"type":"reasoning","summary":[],"encrypted_content":"ciphertext"},{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Native"}]}]}}]);
    let module = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../desktop/openai.js");
    for vision in [false, true] {
        let mut child=Command::new("node").args(["-e","let s='';process.stdin.on('data',b=>s+=b);process.stdin.on('end',()=>{const x=JSON.parse(s);process.stdout.write(JSON.stringify(require(process.argv[1]).convert(x.messages,x.vision)))})",&module.to_string_lossy()]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                json!({"messages":messages,"vision":vision})
                    .to_string()
                    .as_bytes(),
            )
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let original: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            responses::convert_messages(messages.as_array().unwrap(), "", vision).unwrap(),
            original
        );
    }
}

#[test]
fn request_options_preserve_tools_cache_effort_fast_and_output_limits() {
    let server = Server::new(|_| Reply::sse(answer()));
    let options = ResponsesOptions {
        tools: vec![
            json!({"type":"function","function":{"name":"read_file","description":"Read","parameters":{"type":"object","properties":{"path":{"type":"string"}}}}}),
        ],
        max_tokens: Some(900),
        output_limit: Some(500),
        effort: "ultra".into(),
        ultra_effort: Some("max".into()),
        fast: true,
        speed: "fast".into(),
        session: "chat-fixture".into(),
        ..ResponsesOptions::default()
    };
    let result = run(&server, &options).unwrap();
    assert_eq!(result["content"], "Hello 火山");
    assert_eq!(result["usage"]["cached_tokens"], 3);
    assert_eq!(result["serviceTier"], "priority");
    let requests = server.requests();
    let body = &requests[0]["body"];
    assert_eq!(requests[0]["path"], "/v1/responses");
    assert_eq!(
        requests[0]["headers"]["authorization"],
        "Bearer fixture-only"
    );
    assert_eq!(body["store"], false);
    assert_eq!(body["reasoning"], json!({"effort":"max","summary":"auto"}));
    assert_eq!(body["service_tier"], "priority");
    assert_eq!(body["max_output_tokens"], 500);
    assert_eq!(body["prompt_cache_key"], "chat-fixture");
    assert_eq!(body["tools"][0]["name"], "read_file");
    assert_eq!(body["tools"][0]["strict"], false);
    assert_eq!(body["parallel_tool_calls"], true);
}

#[test]
fn streamed_text_reasoning_tools_and_native_items_match_original_contract() {
    let body = event(json!({"type":"response.output_item.added","item":{"type":"reasoning"}}))
        + &event(json!({"type":"response.reasoning_summary_text.delta","delta":"Thinking"}))
        + &event(
            json!({"type":"response.output_item.done","item":{"id":"server-reasoning-id","type":"reasoning","summary":[{"type":"summary_text","text":"Thinking"}],"encrypted_content":"opaque"}}),
        )
        + &event(json!({"type":"response.output_text.delta","item_id":"m1","delta":"One"}))
        + &event(json!({"type":"response.output_text.delta","item_id":"m2","delta":"Two"}))
        + &event(
            json!({"type":"response.output_item.done","item":{"id":"server-message-id","type":"message","role":"assistant","content":[{"type":"output_text","text":"Two"},{"type":"refusal","refusal":"not replayed"}]}}),
        )
        + &event(json!({"type":"response.function_call_arguments.delta","delta":"{\"path\":"}))
        + &event(
            json!({"type":"response.output_item.done","item":{"id":"server-call-id","type":"function_call","call_id":"call1","name":"read_file","arguments":"{\"path\":\"a\"}"}}),
        )
        + &terminal();
    let server = Server::new(move |_| Reply::sse(body.clone()));
    let mut events = Vec::new();
    let result = responses::complete(
        &server.config(),
        &[],
        "",
        &ResponsesOptions::default(),
        |event| events.push(event),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result["content"], "One\n\nTwo");
    assert_eq!(result["reasoning"], "Thinking");
    assert_eq!(result["toolCalls"][0]["id"], "call1");
    assert_eq!(result["finishReason"], "tool_calls");
    assert_eq!(result["native"]["items"][0]["encrypted_content"], "opaque");
    assert!(
        result["native"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item.get("id").is_none())
    );
    assert_eq!(
        result["native"]["items"][1]["content"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(events.iter().any(|event| event["type"] == "reasoning"));
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "activity" && event["calling"] == true)
    );
    assert!(
        events
            .iter()
            .any(|event| event["type"] == "content" && event["delta"] == "\n\n")
    );
}

#[test]
fn explicit_unsupported_summary_retries_locally_but_invalid_effort_never_downgrades() {
    let mut n = 0;
    let server = Server::new(move |_| {
        n += 1;
        if n % 2 == 1 {
            Reply::json(
                400,
                json!({"error":{"message":"no summary","code":"unsupported_parameter","param":"reasoning.summary"}}),
            )
        } else {
            Reply::sse(answer())
        }
    });
    let options = ResponsesOptions {
        effort: "high".into(),
        ..ResponsesOptions::default()
    };
    run(&server, &options).unwrap();
    run(&server, &options).unwrap();
    let requests = server.requests();
    assert_eq!(requests.len(), 4);
    for index in [0, 2] {
        assert_eq!(requests[index]["body"]["reasoning"]["summary"], "auto");
        assert!(
            requests[index + 1]["body"]["reasoning"]
                .get("summary")
                .is_none()
        );
        assert_eq!(requests[index + 1]["body"]["reasoning"]["effort"], "high");
    }
    let server = Server::new(|_| {
        Reply::json(
            400,
            json!({"error":{"message":"bad effort","code":"unsupported_value","param":"reasoning.effort"}}),
        )
    });
    let error = run(&server, &options).unwrap_err();
    let error = error.downcast_ref::<ResponsesError>().unwrap();
    assert_eq!(error.status, 400);
    assert_eq!(error.code, "unsupported_value");
    assert_eq!(error.param, "reasoning.effort");
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn unsupported_reasoning_or_include_retries_only_the_rejected_request() {
    for param in ["reasoning", "include[0]"] {
        let param = param.to_owned();
        let error_param = param.clone();
        let mut first = true;
        let server = Server::new(move |_| {
            if first {
                first = false;
                Reply::json(
                    400,
                    json!({"error":{"code":"unknown_parameter","param":error_param}}),
                )
            } else {
                Reply::sse(answer())
            }
        });
        run(&server, &ResponsesOptions::default()).unwrap();
        let requests = server.requests();
        assert!(requests[1]["body"].get("include").is_none());
        if param == "reasoning" {
            assert!(requests[1]["body"].get("reasoning").is_none());
        }
    }
}

#[test]
fn terminal_incomplete_errors_and_clean_eof_are_distinct() {
    for (reason, expected) in [
        ("max_output_tokens", "length"),
        ("content_filter", "content_filter"),
    ] {
        let server = Server::new(move |_| {
            Reply::sse(event(
                json!({"type":"response.incomplete","response":{"incomplete_details":{"reason":reason}}}),
            ))
        });
        assert_eq!(
            run(&server, &ResponsesOptions::default()).unwrap()["finishReason"],
            expected
        );
    }
    let server = Server::new(|_| {
        Reply::sse(event(
            json!({"type":"response.failed","response":{"error":{"message":"overloaded","code":"overloaded","status_code":503}}}),
        ))
    });
    let error = run(&server, &ResponsesOptions::default()).unwrap_err();
    let error = error.downcast_ref::<ResponsesError>().unwrap();
    assert_eq!(error.status, 503);
    assert_eq!(error.code, "overloaded");
    let server =
        Server::new(|_| Reply::sse(event(json!({"type":"error","message":"plain failure"}))));
    let error = run(&server, &ResponsesOptions::default()).unwrap_err();
    assert_eq!(error.downcast_ref::<ResponsesError>().unwrap().code, "");
    let server = Server::new(|_| {
        Reply::sse(
            event(json!({"type":"response.output_text.delta","delta":"partial"}))
                + "data: [DONE]\n\n",
        )
    });
    assert_eq!(
        run(&server, &ResponsesOptions::default())
            .unwrap_err()
            .downcast_ref::<ResponsesError>()
            .unwrap()
            .code,
        "network"
    );
    let server = Server::new(|_| Reply::sse("data: {bad json}\n\n".into()));
    assert_eq!(
        run(&server, &ResponsesOptions::default())
            .unwrap_err()
            .downcast_ref::<ResponsesError>()
            .unwrap()
            .code,
        "protocol"
    );
}

#[test]
fn heartbeat_chunks_keep_stream_alive_but_silence_and_cancellation_interrupt() {
    let server = Server::new(|_| {
        let mut reply = Reply::sse(String::new());
        reply.chunks = (0..5)
            .map(|_| (Duration::from_millis(30), b": alive\r\n\r\n".to_vec()))
            .collect();
        reply.chunks.push((Duration::ZERO, answer().into_bytes()));
        reply
    });
    let options = ResponsesOptions {
        quiet_timeout: Some(Duration::from_millis(80)),
        ..ResponsesOptions::default()
    };
    assert!(run(&server, &options).is_ok());
    let server = Server::new(|_| {
        let mut reply = Reply::sse(answer());
        reply.chunks[0].0 = Duration::from_millis(600);
        reply
    });
    let started = Instant::now();
    let error = run(&server, &options).unwrap_err();
    assert_eq!(
        error.downcast_ref::<ResponsesError>().unwrap().code,
        "network"
    );
    assert!(started.elapsed() < Duration::from_millis(400));
    let server = Server::new(|_| {
        let mut reply = Reply::sse(answer());
        reply.delay = Duration::from_millis(600);
        reply
    });
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let timer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(80));
        flag.store(true, Ordering::Release);
    });
    let started = Instant::now();
    let error = responses::complete(
        &server.config(),
        &[],
        "",
        &ResponsesOptions::default(),
        |_| {},
        &cancel,
    )
    .unwrap_err();
    assert!(error.downcast_ref::<ResponsesError>().unwrap().aborted);
    assert!(started.elapsed() < Duration::from_millis(400));
    timer.join().unwrap();
}

#[test]
fn chatgpt_uses_explicit_account_headers_and_does_not_apply_api_key_fallbacks() {
    let server = Server::new(|_| Reply::sse(answer()));
    let mut config = server.config();
    config.id = "chatgpt".into();
    let options = ResponsesOptions {
        account: Some(ChatGptCredentials {
            access: "fixture-access".into(),
            account: "fixture-account".into(),
            residency: "eu".into(),
        }),
        fast: true,
        speed: "fast".into(),
        session: "fixture-session".into(),
        ..ResponsesOptions::default()
    };
    responses::complete(&config, &[], "", &options, |_| {}, &AtomicBool::new(false)).unwrap();
    let request = &server.requests()[0];
    assert_eq!(request["headers"]["authorization"], "Bearer fixture-access");
    assert_eq!(request["headers"]["chatgpt-account-id"], "fixture-account");
    assert_eq!(request["headers"]["session-id"], "fixture-session");
    assert_eq!(
        request["headers"]["x-codex-routing-hint"],
        "model=gpt-fixture;tier=priority"
    );
    assert_eq!(
        request["headers"]["x-openai-internal-codex-residency"],
        "eu"
    );
    assert!(!format!("{options:?}").contains("fixture-access"));
    let error = responses::complete(
        &config,
        &[],
        "",
        &ResponsesOptions::default(),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert_eq!(
        error.downcast_ref::<ResponsesError>().unwrap().code,
        "auth_required"
    );
}

#[test]
fn native_attachments_become_responses_text_and_image_parts() {
    let root = std::env::temp_dir().join(format!("scoria-responses-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    let path = root.join("note.txt");
    fs::write(&path, "Attached text 🦆").unwrap();
    let reader = scoria::attachments::AttachmentReader::new(vec![]);
    let file = reader.read(&path);
    let message = json!({"role":"user","text":"Read it","attachments":[file]});
    let converted = responses::convert_messages(&[message], "", true).unwrap();
    assert!(converted.to_string().contains("Attached text 🦆"));
    assert!(converted.to_string().contains("Read it"));
    let _ = fs::remove_dir_all(root);
    let messages = [
        json!({"role":"user","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,fixture"}}]}),
    ];
    assert_eq!(
        responses::convert_messages(&messages, "", true).unwrap()["input"][0]["content"][0]["type"],
        "input_image"
    );
    assert_eq!(
        responses::convert_messages(&messages, "", false).unwrap()["input"][0]["content"][0]["type"],
        "input_text"
    );
}

#[test]
fn model_catalogue_intersects_entitlements_and_preserves_rich_metadata() {
    let server = Server::new(|request| {
        if request["path"] == "/v1/models" {
            Reply::json(
                200,
                json!({"data":[{"id":"gpt-rich","created":1},{"id":"gpt-7-new","created":10},{"id":"gpt-blocked","created":20},{"id":"text-embedding-fixture","created":99}]}),
            )
        } else {
            Reply::json(
                200,
                json!({"models":[{"slug":"gpt-rich","display_name":"Rich Model","visibility":"list","priority":1,"max_context_window":1000000,"max_output_tokens":64000,"input_modalities":["text","image"],"supported_reasoning_levels":["none",{"effort":"medium"},"max","ultra"],"multi_agent_reasoning_effort":"max","default_reasoning_level":"medium","service_tiers":[{"id":"priority"}]},{"slug":"gpt-blocked","supported_in_api":false}]}),
            )
        }
    });
    let options = ModelCatalogOptions {
        codex_url: format!("{}/codex", server.url),
        ..ModelCatalogOptions::default()
    };
    let models = responses::models(
        &server.config(),
        &[
            "manual-model".into(),
            "manual-model".into(),
            "gpt-blocked".into(),
        ],
        &options,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(models.len(), 3);
    assert_eq!(models[0]["id"], "openai:gpt-rich");
    assert_eq!(models[0]["api"], "gpt-rich");
    assert_eq!(models[0]["context"], 1000000);
    assert_eq!(models[0]["output"], 64000);
    assert_eq!(models[0]["ultraEffort"], "max");
    assert_eq!(models[0]["fast"], true);
    assert_eq!(models[1]["api"], "gpt-7-new");
    assert_eq!(models[2]["api"], "manual-model");
}

#[test]
fn unavailable_rich_catalogue_falls_back_and_etag_is_account_scoped() {
    let server = Server::new(|request| {
        if request["path"] == "/v1/models" {
            Reply::json(
                200,
                json!({"data":[{"id":"gpt-8-new","created":2},{"id":"o3-fixture","created":1},{"id":"gpt-8-audio","created":3}]}),
            )
        } else {
            Reply::json(403, json!({"error":{"message":"catalogue unavailable"}}))
        }
    });
    let options = ModelCatalogOptions {
        codex_url: format!("{}/codex", server.url),
        ..ModelCatalogOptions::default()
    };
    let models =
        responses::models(&server.config(), &[], &options, &AtomicBool::new(false)).unwrap();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0]["api"], "gpt-8-new");
    assert_eq!(models[0]["context"], 272000);
    let server = Server::new(|request| {
        if request["path"] == "/v1/models" {
            Reply::json(200, json!({"data":[{"id":"gpt-rich"}]}))
        } else if request["headers"]["if-none-match"] == "fixture-etag" {
            Reply {
                status: 304,
                headers: Vec::new(),
                chunks: Vec::new(),
                delay: Duration::ZERO,
            }
        } else {
            let mut reply = Reply::json(
                200,
                json!({"models":[{"slug":"gpt-rich","visibility":"list","display_name":"Cached"}]}),
            );
            reply.headers.push(("etag".into(), "fixture-etag".into()));
            reply
        }
    });
    let options = ModelCatalogOptions {
        codex_url: format!("{}/codex", server.url),
        ..ModelCatalogOptions::default()
    };
    let config = server.config();
    let first = responses::models(&config, &[], &options, &AtomicBool::new(false)).unwrap();
    let second = responses::models(&config, &[], &options, &AtomicBool::new(false)).unwrap();
    assert_eq!(first, second);
    let mut other = config.clone();
    other.api_key = "another-fixture-key".into();
    responses::models(&other, &[], &options, &AtomicBool::new(false)).unwrap();
    let requests = server.requests();
    assert_eq!(requests[3]["headers"]["if-none-match"], "fixture-etag");
    assert!(requests[5]["headers"].get("if-none-match").is_none());
}

#[test]
fn rate_limit_headers_match_reference_units_and_missing_values() {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-ratelimit-remaining-requests", "12".parse().unwrap());
    headers.insert("x-ratelimit-limit-requests", "100".parse().unwrap());
    headers.insert("x-ratelimit-reset-requests", "1m2.5s".parse().unwrap());
    headers.insert("x-ratelimit-remaining-tokens", "500".parse().unwrap());
    assert_eq!(
        responses::rate_limits(&headers).unwrap(),
        json!({"requests":{"left":12.0,"limit":100.0,"resetAfterSec":63.0},"tokens":{"left":500.0,"limit":null}})
    );
}
