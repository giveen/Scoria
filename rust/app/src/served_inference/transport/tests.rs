use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::Instant,
};

struct Peer {
    address: String,
    stop: Arc<AtomicBool>,
    requests: Arc<Mutex<Vec<Value>>>,
    thread: Option<thread::JoinHandle<()>>,
}
impl Peer {
    fn new(case: &Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let done = stop.clone();
        let captured = requests.clone();
        let case = case.clone();
        let thread = thread::spawn(move || {
            let mut at = 0;
            while !done.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let mut buffer = [0; 4096];
                        let (header, body) = loop {
                            let count = match stream.read(&mut buffer) {
                                Ok(0) | Err(_) => break (String::new(), Vec::new()),
                                Ok(count) => count,
                            };
                            bytes.extend_from_slice(&buffer[..count]);
                            if let Some(split) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                                let header = String::from_utf8_lossy(&bytes[..split]);
                                let length = header
                                    .lines()
                                    .find_map(|line| {
                                        line.to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                            .and_then(|v| v.trim().parse::<usize>().ok())
                                    })
                                    .unwrap_or(0);
                                if bytes.len() >= split + 4 + length {
                                    break (
                                        header.into_owned(),
                                        bytes[split + 4..split + 4 + length].to_vec(),
                                    );
                                }
                            }
                        };
                        if header.is_empty() {
                            continue;
                        }
                        let line = header.lines().next().unwrap();
                        let path = line.split_whitespace().nth(1).unwrap();
                        if line.starts_with("GET ") {
                            let found = case["protocol"] == "ollama"
                                && matches!(path, "/api/tags" | "/api/ps");
                            let body = if found { "{\"models\":[]}" } else { "{}" };
                            let _ = write!(
                                stream,
                                "HTTP/1.1 {} Fixture\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                                if found { 200 } else { 404 },
                                body.len()
                            );
                            continue;
                        }
                        let header_value = |name: &str| {
                            header
                                .lines()
                                .skip(1)
                                .find_map(|line| {
                                    line.split_once(':')
                                        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
                                        .map(|(_, value)| json!(value.trim()))
                                })
                                .unwrap_or(Value::Null)
                        };
                        captured.lock().unwrap().push(json!({"path":path,"body":serde_json::from_slice::<Value>(&body).unwrap(),"authorization":header_value("authorization"),"session":header_value("x-session-id"),"conversations":header_value("x-session-conversations")}));
                        let responses = case["responses"].as_array().unwrap();
                        let response = &responses[at.min(responses.len() - 1)];
                        at += 1;
                        let status = response["status"].as_u64().unwrap_or(200);
                        let chunks = response["chunks"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|chunk| {
                                chunk
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .map(|n| n.as_u64().unwrap() as u8)
                                    .collect::<Vec<_>>()
                            })
                            .collect::<Vec<_>>();
                        let length = chunks.iter().map(Vec::len).sum::<usize>();
                        if let Some(delay) = response["headerDelay"].as_u64() {
                            thread::sleep(Duration::from_millis(delay));
                        }
                        let content = response["contentType"].as_str().unwrap_or(
                            if case["protocol"] == "ollama" {
                                "application/x-ndjson"
                            } else {
                                "text/event-stream"
                            },
                        );
                        if write!(stream,"HTTP/1.1 {status} Fixture\r\nContent-Type: {content}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n").is_err(){continue;}
                        for chunk in chunks {
                            if stream.write_all(&chunk).is_err() {
                                break;
                            }
                            thread::sleep(Duration::from_millis(1));
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2))
                    }
                    Err(error) => panic!("{error}"),
                }
            }
        });
        Self {
            address,
            stop,
            requests,
            thread: Some(thread),
        }
    }
    fn request(&self, input: &Value, protocol: &str) -> Value {
        let mut request = input.clone();
        let local = protocol == "ollama" || request["provider"] == "basalt";
        request["provider"] = json!(if protocol == "ollama" {
            "local"
        } else {
            input["provider"].as_str().unwrap_or("custom")
        });
        request["address"] = json!(self.address);
        request["key"] = json!(if local { &self.address } else { "owned-token" });
        request
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}
fn chunks(text: &str) -> Value {
    json!(
        text.as_bytes()
            .chunks(7)
            .map(|s| s.to_vec())
            .collect::<Vec<_>>()
    )
}
fn response(text: &str) -> Value {
    json!({"chunks":chunks(text)})
}
#[test]
fn fragmented_native_json_preserves_finish_reasons_usage_and_refusal_safety() {
    for finish in [
        "stop",
        "length",
        "content_filter",
        "insufficient_system_resource",
        "provider_specific_reason",
    ] {
        let usage =
            json!({"prompt_tokens":7,"completion_tokens":3,"cached_tokens":2,"written_tokens":1});
        let call = json!({"id":"owned-json","type":"function","function":{"name":"owned_tool","arguments":"{}"}});
        let body=json!({"choices":[{"message":{"role":"assistant","content":"Owned JSON 😀","reasoning_content":"Owned thought","tool_calls":[call]},"finish_reason":finish}],"usage":usage}).to_string();
        let mut reply = response(&body);
        reply["contentType"] = json!("application/json; charset=utf-8");
        let case = json!({"protocol":"sse","responses":[reply]});
        let peer = Peer::new(&case);
        let mut events = vec![];
        let result = stream(
            &peer.request(&request(), "sse"),
            |event| events.push(event),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result["finishReason"], finish);
        assert_eq!(result["usage"], usage);
        assert_eq!(result["content"], "Owned JSON 😀");
        assert_eq!(result["reasoning"], "Owned thought");
        assert_eq!(
            result["toolCalls"].as_array().unwrap().len(),
            usize::from(!matches!(finish, "length" | "content_filter"))
        );
        assert_eq!(
            events,
            vec![
                json!({"type":"reasoning","delta":"Owned thought"}),
                json!({"type":"content","delta":"Owned JSON 😀"})
            ]
        );
        assert_eq!(peer.requests.lock().unwrap().len(), 1);
    }
}
fn failure_response(message: &str) -> Value {
    json!({"status":400,"chunks":chunks(&json!({"error":{"message":message}}).to_string())})
}
fn request() -> Value {
    json!({"model":"owned-fixture","window":131072,"maxTokens":4096,"effort":"none","thinking":"levels","vision":true,"messages":[{"role":"system","content":"Owned system"},{"role":"user","content":[{"type":"text","text":"Owned question"},{"type":"image_url","image_url":{"url":"data:image/png;base64,b3duZWQ="}}]}],"tools":[{"type":"function","function":{"name":"owned_tool","description":"Owned tool","parameters":{"type":"object","properties":{}}}}]})
}
fn normalize(value: &mut Value) {
    match value {
        Value::Object(map) => {
            if map.get("type") == Some(&json!("function"))
                && map
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| id.starts_with("call_"))
            {
                map.insert("id".into(), json!("<generated>"));
            }
            for value in map.values_mut() {
                normalize(value);
            }
        }
        Value::Array(values) => {
            for value in values {
                normalize(value)
            }
        }
        _ => {}
    }
}

#[test]
fn unchanged_source_streams_match_actual_owned_http_requests_events_results_and_refusals() {
    let success = "data: {\"choices\":[{\"delta\":{\"content\":\"Owned 😀\",\"reasoning_content\":\"Thought\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":7,\"completion_tokens\":9,\"prompt_tokens_details\":{\"cached_tokens\":3}}}\n\ndata: [DONE]\n";
    let ollama = "{\"message\":{\"thinking\":\"Thought\",\"content\":\"Owned 😀\",\"tool_calls\":[{\"function\":{\"name\":\"owned_tool\",\"arguments\":{\"path\":\"owned.txt\"}}}]}}\n{\"done\":true,\"done_reason\":\"stop\",\"prompt_eval_count\":7,\"eval_count\":9}\n";
    let call = |finish: &str| {
        format!(
            "data: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"id\":\"owned-id\",\"index\":0,\"function\":{{\"name\":\"owned_\",\"arguments\":\"{{\\\"path\\\":\"}}}}]}}}}]}}\ndata: {{\"choices\":[{{\"delta\":{{\"tool_calls\":[{{\"index\":0,\"function\":{{\"name\":\"tool\",\"arguments\":\"\\\"owned.txt\\\"}}\"}}}}]}},\"finish_reason\":\"{finish}\"}}]}}\ndata: [DONE]\n"
        )
    };
    let mut cases = vec![
        json!({"protocol":"sse","requests":[request()],"responses":[response(success)]}),
        json!({"protocol":"sse","requests":[request()],"responses":[response(&call("stop"))]}),
        json!({"protocol":"sse","requests":[request()],"responses":[response(&call("length"))]}),
        json!({"protocol":"sse","requests":[request()],"responses":[response(&call("content_filter"))]}),
        json!({"protocol":"sse","requests":[request()],"responses":[response("data: broken\nignored\ndata: [DONE]")]}),
        json!({"protocol":"sse","requests":[request()],"responses":[response("data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"},\"finish_reason\":\"stop\"}]}\n")]}),
        json!({"protocol":"sse","requests":[request()],"responses":[response("data: {\"choices\":[{\"delta\":{\"content\":\"Partial\"}}]}\n")]}),
        json!({"protocol":"sse","requests":[request()],"responses":[response("data: {\"error\":{\"message\":\"Owned quota\",\"status\":429,\"code\":\"insufficient_quota\"}}\n")]}),
        json!({"protocol":"ollama","requests":[request()],"responses":[response(ollama)]}),
        json!({"protocol":"ollama","requests":[request()],"responses":[response(&ollama.replace("stop","length"))]}),
        json!({"protocol":"ollama","requests":[request()],"responses":[response("{\"message\":{\"content\":\"Partial\"}}\n{\"error\":\"Owned failure\"}\n")]}),
        json!({"protocol":"ollama","requests":[request()],"responses":[response("{\"message\":{\"content\":\"Partial\"}}\n")]}),
    ];
    // Source's streamed FINISH set deliberately treats this as stop. Native
    // JSON compatibility must preserve it instead; test both boundaries.
    cases.push(json!({"protocol":"sse","requests":[request()],"responses":[response("data: {\"choices\":[{\"delta\":{\"content\":\"Owned streamed text\"},\"finish_reason\":\"insufficient_system_resource\"}]}\n\ndata: {\"choices\":[],\"usage\":{\"prompt_tokens\":11,\"completion_tokens\":4}}\n\ndata: [DONE]\n")]}));
    for protocol in ["sse", "ollama"] {
        let valid = if protocol == "ollama" {
            ollama
        } else {
            success
        };
        cases.push(json!({"protocol":protocol,"requests":[request(),request()],"responses":[failure_response("tools and images and reasoning unsupported"),failure_response("images and reasoning unsupported"),failure_response("reasoning unsupported"),response(valid),response(valid)]}));
        let mut high = request();
        high["effort"] = json!("high");
        cases.push(json!({"protocol":protocol,"requests":[request(),high],"responses":[failure_response("reasoning none unsupported"),response(valid),response(valid)]}));
    }
    let mut basalt = request();
    basalt["provider"] = json!("basalt");
    basalt["session"] = json!("owned-session");
    cases.push(json!({"protocol":"sse","requests":[basalt],"responses":[response(success)]}));
    cases.push(json!({"protocol":"sse","requests":[request(),request()],"responses":[{"status":404,"chunks":chunks("{}")},response(success),response(success)]}));
    cases.push(json!({"protocol":"sse","requests":[request()],"responses":[response(&format!("\u{feff}{success}"))]}));
    let mut incomplete = b"data: {\"choices\":[{\"delta\":{\"content\":\"".to_vec();
    incomplete.push(0xff);
    incomplete.extend_from_slice(b"\"},\"finish_reason\":\"stop\"}]}");
    incomplete.extend_from_slice(&[0xf0, 0x9f]);
    cases.push(json!({"protocol":"sse","requests":[request()],"responses":[{"chunks":incomplete.chunks(7).map(|bytes|bytes.to_vec()).collect::<Vec<_>>()}]}));
    cases.push(json!({"protocol":"ollama","requests":[request()],"responses":[response("{\"error\":{\"message\":42}}\n")]}));
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/served_stream.cjs"))
        .arg(&root)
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
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        original[1]["results"][0]["result"]["toolCalls"][0]["function"]["name"],
        "owned_tool"
    );
    assert_eq!(
        original[1]["results"][0]["result"]["finishReason"],
        "tool_calls"
    );
    assert_eq!(original[2]["results"][0]["result"]["toolCalls"], json!([]));
    assert_eq!(
        original[3]["results"][0]["result"]["finishReason"],
        "content_filter"
    );
    assert_eq!(
        original[3]["results"][0]["result"]["toolCalls"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    for (case, expected) in cases.iter().zip(original) {
        let peer = Peer::new(case);
        let mut results = Vec::new();
        for input in case["requests"].as_array().unwrap() {
            let mut events = Vec::new();
            let result = stream(
                &peer.request(input, case["protocol"].as_str().unwrap()),
                |event| events.push(event),
                &AtomicBool::new(false),
            );
            let value = match result {
                Ok(result) => json!({"result":result,"events":events,"error":null}),
                Err(error) => {
                    let problem = CatalogueError::from_error(&error);
                    json!({"result":null,"events":events,"error":{"message":problem.message,"status":problem.status,"code":problem.code}})
                }
            };
            results.push(value);
        }
        let mut actual =
            json!({"results":results,"requests":peer.requests.lock().unwrap().clone()});
        let mut expected = expected;
        normalize(&mut actual);
        normalize(&mut expected);
        assert_eq!(actual, expected, "{}", case["protocol"]);
    }
    println!("{} original stream protocol scenarios matched", cases.len());
}

#[test]
fn cancelled_slow_headers_close_only_the_owned_request_and_json_errors_stay_errors() {
    let mut slow = response("data: [DONE]\n");
    slow["headerDelay"] = json!(300);
    let case = json!({"protocol":"sse","responses":[slow,response("data: {\"choices\":[{\"delta\":{\"content\":\"Next request\"},\"finish_reason\":\"stop\"}]}\ndata: [DONE]\n")]});
    let peer = Peer::new(&case);
    let cancel = AtomicBool::new(false);
    let mut input = request();
    input["tools"] = json!([]);
    input["vision"] = json!(false);
    let input = peer.request(&input, "sse");
    let before = Instant::now();
    thread::scope(|scope| {
        let task = scope.spawn(|| stream(&input, |_| {}, &cancel));
        while peer.requests.lock().unwrap().is_empty() {
            assert!(before.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(5));
        }
        cancel.store(true, Ordering::Release);
        assert!(
            task.join()
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("cancel")
        );
    });
    assert!(before.elapsed() < Duration::from_millis(250));
    let result = stream(&input, |_| {}, &AtomicBool::new(false)).unwrap();
    assert_eq!(result["content"], "Next request");
    let mut error = response(
        "{\"error\":{\"message\":\"Owned rejection\",\"status\":403,\"code\":\"content_filter\"}}",
    );
    error["contentType"] = json!("application/json");
    let peer = Peer::new(&json!({"protocol":"sse","responses":[error]}));
    let error = stream(
        &peer.request(&request(), "sse"),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap_err();
    let error = error.downcast_ref::<CatalogueError>().unwrap();
    assert_eq!(error.status, 403);
    assert_eq!(error.code, "content_filter");
}

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-served-agent-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.join("workspace")).unwrap();
        std::fs::create_dir_all(path.join("profile")).unwrap();
        Self(path)
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
fn tool_reply(finish: &str, args: &str) -> Value {
    response(&format!(
        "data: {}\n\ndata: [DONE]\n",
        json!({"choices":[{"delta":{"tool_calls":[{"id":"owned-effect","index":0,"type":"function","function":{"name":"write_file","arguments":args}}]},"finish_reason":finish}]})
    ))
}
fn final_reply() -> Value {
    response(
        "data: {\"choices\":[{\"delta\":{\"content\":\"Finished\"},\"finish_reason\":\"stop\"}]}\ndata: [DONE]\n",
    )
}
fn scope(temp: &Temporary, full: bool) -> crate::agent::AgentContext {
    crate::agent::AgentContext {
        plans: None,
        questions: None,
        quiet: false,
        rules: None,
        compaction: None,
        project: true,
        cwd: temp.0.join("workspace"),
        private_root: temp.0.join("profile"),
        permission_mode: crate::permissions::ModeHandle::new(if full {
            crate::permissions::Mode::Full
        } else {
            crate::permissions::Mode::Ask
        }),
        permission_grants: None,
        mcp: BTreeMap::new(),
        skills: None,
        routines: None,
        helpers: None,
    }
}

#[test]
fn actual_agent_keeps_content_filter_calls_but_never_executes_length_or_invalid_arguments() {
    for (finish, args, full, allow, approvals, effect) in [
        (
            "length",
            r#"{"path":"effect.txt","content":"owned"}"#,
            true,
            true,
            0,
            false,
        ),
        (
            "length",
            r#"{"path":"effect.txt","content":"cut""#,
            false,
            true,
            0,
            false,
        ),
        (
            "content_filter",
            r#"{"path":"effect.txt","content":"owned"}"#,
            false,
            true,
            1,
            true,
        ),
        (
            "content_filter",
            r#"{"path":"effect.txt","content":"owned"}"#,
            false,
            false,
            1,
            false,
        ),
        (
            "content_filter",
            r#"{"path":"effect.txt","content":"cut""#,
            false,
            true,
            0,
            false,
        ),
        (
            "content_filter",
            r#"{"path":"effect.txt"}"#,
            true,
            true,
            0,
            false,
        ),
        (
            "content_filter",
            r#"{"path":"../outside.txt","content":"forbidden"}"#,
            true,
            true,
            0,
            false,
        ),
    ] {
        let temp = Temporary::new();
        let peer = Peer::new(
            &json!({"protocol":"sse","responses":[tool_reply(finish,args),final_reply()]}),
        );
        let config = ProviderConfig {
            id: "custom".into(),
            base_url: peer.address.clone(),
            model: "owned-agent".into(),
            ..Default::default()
        };
        let scope = scope(&temp, full);
        let mut observed = 0;
        let result = crate::agent::run(
            &config,
            &[json!({"role":"user","content":"Owned fixture"})],
            "Fixture",
            &scope,
            |event| {
                if let crate::agent::AgentEvent::Approval { reply, .. } = event {
                    assert!(!temp.0.join("workspace/effect.txt").exists());
                    observed += 1;
                    reply.send(allow).unwrap();
                }
            },
            &AtomicBool::new(false),
        );
        if finish == "content_filter" && serde_json::from_str::<Value>(args).is_err() {
            assert!(result.is_err());
        } else {
            result.unwrap();
        }
        assert_eq!(observed, approvals, "{finish}:{args}");
        assert_eq!(
            temp.0.join("workspace/effect.txt").exists(),
            effect,
            "{finish}:{args}"
        );
        let outside_expected =
            finish == "content_filter" && args.contains("../outside.txt") && full && allow;
        assert_eq!(
            temp.0.join("outside.txt").exists(),
            outside_expected,
            "{finish}:{args}"
        );
    }
    let temp = Temporary::new();
    let args = json!({"path":temp.0.join("profile/private.txt"),"content":"forbidden"}).to_string();
    let peer = Peer::new(
        &json!({"protocol":"sse","responses":[tool_reply("content_filter",&args),final_reply()]}),
    );
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: peer.address.clone(),
        model: "private-guard".into(),
        ..Default::default()
    };
    crate::agent::run(
        &config,
        &[json!({"role":"user","content":"Owned fixture"})],
        "Fixture",
        &scope(&temp, true),
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(!temp.0.join("profile/private.txt").exists());
}

#[test]
fn intermediate_agent_refusal_refresh_is_not_lost_when_the_final_reply_is_not_stale() {
    use std::sync::atomic::AtomicUsize;
    let temp = Temporary::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let called = calls.clone();
    let target = temp.0.join("workspace/effect.txt");
    let target_at_callback = target.clone();
    let peer = Peer::new(
        &json!({"protocol":"sse","responses":[failure_response("tools unsupported"),tool_reply("stop",r#"{"path":"effect.txt","content":"owned"}"#),final_reply()]}),
    );
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: peer.address.clone(),
        model: "stale-owner".into(),
        ..Default::default()
    };
    let options = CompletionOptions {
        served_stale: Some(ModelsStale::new(move || {
            assert!(!target_at_callback.exists());
            called.fetch_add(1, Ordering::AcqRel);
        })),
        window: Some(131072),
        ..Default::default()
    };
    let result = crate::agent::run_with_options(
        &config,
        &[json!({"role":"user","content":"Owned fixture"})],
        "Fixture",
        &scope(&temp, false),
        &options,
        |event| {
            if let crate::agent::AgentEvent::Approval { reply, .. } = event {
                reply.send(true).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::Acquire), 1);
    assert!(target.exists());
    assert!(result.get("stale").is_none());
    assert_eq!(peer.requests.lock().unwrap().len(), 3);
}

#[test]
fn line_and_total_tool_budgets_reject_unbounded_provider_data() {
    assert!(Lines::default().feed(&vec![b'x'; MAX_LINE + 1]).is_err());
    let mut answer = Answer::default();
    let line = format!(
        "data: {}",
        json!({"choices":[{"delta":{"tool_calls":[{"index":MAX_CALLS,"function":{"name":"owned"}}]}}]})
    );
    assert!(answer.line(&line, false, &mut |_| {}).is_err());
    let answer = Answer {
        calls: vec![
            json!({"id":"owned","function":{"name":"owned","arguments":"x".repeat(MAX_REPLY)}}),
        ],
        ..Default::default()
    };
    assert!(answer.finished(false).is_err());
}

#[test]
fn ordinary_summary_passes_its_explicit_writer_window_to_native_ollama() {
    let peer = Peer::new(
        &json!({"protocol":"ollama","responses":[response("{\"message\":{\"content\":\"Owned summary preserving the fixture task.\"}}\n{\"done\":true,\"prompt_eval_count\":7,\"eval_count\":9}\n")]}),
    );
    let config = ProviderConfig {
        id: "local".into(),
        base_url: peer.address.clone(),
        model: "owned-summary".into(),
        ..Default::default()
    };
    let result = crate::compaction::summarize(
        &config,
        &[json!({"role":"user","content":"Owned summary task","text":"Owned summary task"})],
        196608,
        8192,
        0,
        &CompletionOptions::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert!(!result["summary"].as_str().unwrap_or("").is_empty());
    let requests = peer.requests.lock().unwrap();
    assert_eq!(requests[0]["path"], "/api/chat");
    assert_eq!(requests[0]["body"]["options"]["num_ctx"], 196608);
    assert!(requests[0]["body"].get("tools").is_none());
    assert!(requests[0]["authorization"].is_null());
}
