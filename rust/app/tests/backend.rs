use scoria::{
    providers::{self, ProviderConfig},
    store::Store,
    tools,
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
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-native-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn store_preserves_electron_json_format_and_key_validation() {
    let dir = Fixture::new();
    let store = Store::new(dir.0.join("store"));
    assert!(store.read("missing").unwrap().is_none());
    let record = json!({"messages":[{"role":"user","text":"Unicode: 火山 🦆"}],"tokens":0});
    store.write("chats/abc-123", &record).unwrap();
    assert_eq!(store.read("chats/abc-123").unwrap(), Some(record.clone()));
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(dir.0.join("store/chats/abc-123.json")).unwrap())
            .unwrap(),
        record
    );
    for key in [
        "",
        "../escape",
        "/absolute",
        "a/../b",
        "a/b/c",
        "UPPER",
        "a.b",
        "a\\b",
        "a/",
        "é",
    ] {
        assert!(store.read(key).is_err(), "{key}");
        assert!(store.write(key, &json!({})).is_err());
        assert!(store.remove(key).is_err());
    }
    store.remove("chats/abc-123").unwrap();
    store.remove("chats/abc-123").unwrap();
    assert!(store.read("chats/abc-123").unwrap().is_none());
}

#[test]
fn store_reports_corruption_and_serializes_concurrent_writes() {
    let dir = Fixture::new();
    let store = Store::new(dir.0.join("store"));
    let handles: Vec<_> = (0..16)
        .map(|i| {
            let store = store.clone();
            thread::spawn(move || store.write("index", &json!({"writer":i})).unwrap())
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    assert!(store.read("index").unwrap().unwrap()["writer"].is_number());
    assert_eq!(fs::read_dir(store.root()).unwrap().count(), 1);
    fs::write(store.root().join("index.json"), "{broken").unwrap();
    assert!(
        store
            .read("index")
            .unwrap_err()
            .to_string()
            .contains("Invalid JSON")
    );
}

#[cfg(unix)]
#[test]
fn store_and_tools_reject_symbolic_link_escapes() {
    use std::os::unix::fs::symlink;
    let dir = Fixture::new();
    let outside = Fixture::new();
    let store = Store::new(dir.0.join("store"));
    fs::create_dir_all(store.root()).unwrap();
    symlink(&outside.0, store.root().join("chats")).unwrap();
    assert!(store.write("chats/escape", &json!({})).is_err());
    symlink(&outside.0, dir.0.join("linked")).unwrap();
    assert!(
        tools::run(
            "write_file",
            &json!({"path":"linked/new.txt","content":"no"}),
            &dir.0,
            store.root(),
            true
        )
        .is_err()
    );
    assert!(!outside.0.join("new.txt").exists());
}

#[test]
fn filesystem_tools_require_approval_and_preserve_bom_crlf() {
    let dir = Fixture::new();
    let private = dir.0.join("store");
    fs::create_dir_all(&private).unwrap();
    let args = json!({"path":"a.txt","content":"one\ntwo\n"});
    assert!(tools::run("write_file", &args, &dir.0, &private, false).is_err());
    assert!(!dir.0.join("a.txt").exists());
    tools::run("write_file", &args, &dir.0, &private, true).unwrap();
    fs::write(dir.0.join("a.txt"), "\u{feff}one\r\ntwo\r\n").unwrap();
    tools::run(
        "edit_file",
        &json!({"path":"a.txt","old_string":"one\ntwo","new_string":"three\nfour"}),
        &dir.0,
        &private,
        true,
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(dir.0.join("a.txt")).unwrap(),
        "\u{feff}three\r\nfour\r\n"
    );
    let read = tools::run(
        "read_file",
        &json!({"path":"a.txt","offset":2,"limit":1}),
        &dir.0,
        &private,
        false,
    )
    .unwrap();
    assert_eq!(read["text"], "four");
    assert_eq!(read["start"], 2);
    assert_eq!(read["total"], 3);
    assert!(
        tools::run(
            "read_file",
            &json!({"path":"../outside"}),
            &dir.0,
            &private,
            false
        )
        .is_err()
    );
    assert!(
        tools::run(
            "write_file",
            &json!({"path":"store/secrets","content":"no"}),
            &dir.0,
            &private,
            true
        )
        .is_err()
    );
}

#[test]
fn ambiguous_edits_do_not_write_and_listing_does_not_follow_links() {
    let dir = Fixture::new();
    let private = dir.0.join("store");
    fs::write(dir.0.join("a.txt"), "same same").unwrap();
    let args = json!({"path":"a.txt","old_string":"same","new_string":"changed"});
    assert!(tools::run("edit_file", &args, &dir.0, &private, true).is_err());
    assert_eq!(
        fs::read_to_string(dir.0.join("a.txt")).unwrap(),
        "same same"
    );
    let mut all = args;
    all["replace_all"] = json!(true);
    assert_eq!(
        tools::run("edit_file", &all, &dir.0, &private, true).unwrap()["replaced"],
        2
    );
    let listed = tools::run("list_files", &json!({}), &dir.0, &private, false).unwrap();
    assert!(listed["text"].as_str().unwrap().contains("a.txt"));
}

fn server(body: String, status: &str, content_type: &str) -> (String, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let status = status.to_owned();
    let content_type = content_type.to_owned();
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(10)))
            .unwrap();
        let mut request = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let n = socket.read(&mut buffer).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..n]);
            if let Some(at) = request.windows(4).position(|v| v == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&request[..at]);
                let size = headers
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if request.len() >= at + 4 + size {
                    break;
                }
            }
        }
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(response.as_bytes()).unwrap();
        String::from_utf8(request).unwrap()
    });
    (address, handle)
}

fn config(address: String, kind: &str) -> ProviderConfig {
    ProviderConfig {
        id: if matches!(kind, "openai" | "anthropic") {
            "custom"
        } else {
            kind
        }
        .into(),
        name: "Fixture".into(),
        base_url: address,
        api_key: "fixture-only".into(),
        model: "fixture-model".into(),
        kind: kind.into(),
    }
}
fn event(value: Value) -> String {
    format!("data: {value}\n\n")
}

#[test]
fn anthropic_json_reply_keeps_blocks_tools_thinking_and_wire_options() {
    let body = json!({"type":"message","role":"assistant","content":[{"type":"thinking","thinking":"reasoned","signature":"signed"},{"type":"text","text":"First"},{"type":"text","text":"Second"},{"type":"tool_use","id":"t1","name":"read_file","input":{"path":"a.txt"}}],"stop_reason":"tool_use","usage":{"input_tokens":7,"output_tokens":4}});
    let (address, peer) = server(body.to_string(), "200 OK", "application/json");
    let options = providers::CompletionOptions {
        max_tokens: Some(128),
        tools: vec![
            json!({"type":"function","function":{"name":"read_file","description":"Read text","parameters":{"type":"object","properties":{"path":{"type":"string"}}}}}),
        ],
        ..Default::default()
    };
    let mut text = String::new();
    let result = providers::complete_with_options(
        &config(address, "anthropic"),
        &[json!({"role":"user","text":"Read it","uiOnly":true})],
        "System",
        &options,
        |delta| text.push_str(&delta),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(text, "First\n\nSecond");
    assert_eq!(result["reasoning"], "reasoned");
    assert_eq!(
        result["toolCalls"][0]["function"]["arguments"],
        "{\"path\":\"a.txt\"}"
    );
    assert_eq!(result["native"]["content"][0]["signature"], "signed");
    assert_eq!(result["usage"]["total_tokens"], 11);
    let request = peer.join().unwrap();
    let (_, body) = request.split_once("\r\n\r\n").unwrap();
    let body: Value = serde_json::from_str(body).unwrap();
    assert_eq!(body["max_tokens"], 128);
    assert_eq!(body["tools"][0]["input_schema"]["type"], "object");
    assert_eq!(
        body["messages"][0],
        json!({"role":"user","content":"Read it"})
    );
}

#[test]
fn openai_sse_streams_utf8_and_keeps_tools_usage_and_system() {
    let body = event(json!({"choices":[{"delta":{"content":"Hello 火山"}}]}))
        + &event(
            json!({"choices":[{"delta":{"reasoning_content":"thought","tool_calls":[{"index":0,"id":"call_1","function":{"name":"read_file","arguments":"{\"path\":"}}]}}]}),
        )
        + &event(
            json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"a.txt\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":10,"completion_tokens":4}}),
        )
        + "data: [DONE]\n\n";
    let (address, handle) = server(body, "200 OK", "text/event-stream");
    let mut deltas = String::new();
    let result = providers::complete(
        &config(address, "openai"),
        &[json!({"role":"user","content":"test"})],
        "system",
        |text| deltas.push_str(&text),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(deltas, "Hello 火山");
    assert_eq!(result["content"], deltas);
    assert_eq!(result["reasoning"], "thought");
    assert_eq!(
        result["toolCalls"][0]["function"]["arguments"],
        "{\"path\":\"a.txt\"}"
    );
    assert_eq!(result["finishReason"], "tool_calls");
    assert_eq!(result["usage"]["prompt_tokens"], 10);
    let request = handle.join().unwrap();
    assert!(request.starts_with("POST /chat/completions"));
    let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(body["messages"][0]["content"], "system");
}

#[test]
fn anthropic_stream_keeps_text_paragraphs_thinking_and_normalized_usage() {
    let body = event(
        json!({"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":2}}}),
    ) + &event(
        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}),
    ) + &event(
        json!({"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"One"}}),
    ) + &event(
        json!({"type":"content_block_start","index":1,"content_block":{"type":"thinking","thinking":""}}),
    ) + &event(
        json!({"type":"content_block_delta","index":1,"delta":{"type":"thinking_delta","thinking":"Reason"}}),
    ) + &event(
        json!({"type":"content_block_start","index":2,"content_block":{"type":"text","text":""}}),
    ) + &event(
        json!({"type":"content_block_delta","index":2,"delta":{"type":"text_delta","text":"Two"}}),
    ) + &event(
        json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}),
    ) + &event(json!({"type":"message_stop"}));
    let (address, handle) = server(body, "200 OK", "text/event-stream");
    let mut deltas = String::new();
    let result = providers::complete(
        &config(address, "anthropic"),
        &[json!({"role":"user","content":"test"})],
        "system",
        |text| deltas.push_str(&text),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(deltas, "One\n\nTwo");
    assert_eq!(result["reasoning"], "Reason");
    assert_eq!(result["finishReason"], "stop");
    assert_eq!(result["usage"]["prompt_tokens"], 12);
    assert_eq!(result["usage"]["total_tokens"], 15);
    let request = handle.join().unwrap();
    assert!(request.starts_with("POST /v1/messages"));
    assert!(request.contains("x-api-key: fixture-only"));
}

#[test]
fn truncated_and_error_streams_fail_instead_of_succeeding() {
    let (address, handle) = server(
        event(json!({"choices":[{"delta":{"content":"partial"}}]})),
        "200 OK",
        "text/event-stream",
    );
    let result = providers::complete(
        &config(address, "openai"),
        &[],
        "",
        |_| {},
        &AtomicBool::new(false),
    );
    assert!(result.unwrap_err().to_string().contains("disconnected"));
    handle.join().unwrap();
    let (address, handle) = server(
        json!({"error":{"message":"model too large"}}).to_string(),
        "503 Service Unavailable",
        "application/json",
    );
    let error = providers::complete(
        &config(address, "openai"),
        &[],
        "",
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<scoria::provider_catalog::CatalogueError>()
            .unwrap()
            .status,
        503
    );
    assert!(error.to_string().contains("model too large"));
    handle.join().unwrap();
}

#[test]
fn length_limited_tool_calls_are_never_executable_and_cancel_is_observed() {
    let body = event(
        json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"cut","function":{"name":"write_file","arguments":"{incomplete"}}]},"finish_reason":"length"}]}),
    ) + "data: [DONE]\n\n";
    let (address, handle) = server(body, "200 OK", "text/event-stream");
    let result = providers::complete(
        &config(address, "openai"),
        &[],
        "",
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result["toolCalls"], json!([]));
    handle.join().unwrap();
    let flag = Arc::new(AtomicBool::new(true));
    flag.store(true, Ordering::Release);
    assert!(
        providers::complete(
            &config("http://127.0.0.1:1".into(), "openai"),
            &[],
            "",
            |_| {},
            &flag
        )
        .unwrap_err()
        .to_string()
        .contains("cancelled")
    );
}

#[test]
fn missing_accounts_cancelled_harness_and_credential_urls_are_rejected() {
    assert!(
        providers::complete(
            &config("http://127.0.0.1:1".into(), "chatgpt"),
            &[],
            "",
            |_| {},
            &AtomicBool::new(false)
        )
        .unwrap_err()
        .to_string()
        .contains("authenticated account")
    );
    assert!(
        providers::complete(
            &config("http://127.0.0.1:1".into(), "antigravity"),
            &[],
            "",
            |_| {},
            &AtomicBool::new(true)
        )
        .unwrap_err()
        .to_string()
        .contains("cancelled")
    );
    let mut copilot = config("/not/a/copilot/executable".into(), "copilot");
    copilot.kind = "copilot-token".into();
    copilot.api_key.clear();
    assert!(
        providers::complete(&copilot, &[], "", |_| {}, &AtomicBool::new(false))
            .unwrap_err()
            .to_string()
            .contains("token is unavailable")
    );
    assert!(
        providers::complete(
            &config("http://secret:password@127.0.0.1:1".into(), "openai"),
            &[],
            "",
            |_| {},
            &AtomicBool::new(false)
        )
        .is_err()
    );
    assert!(
        !format!("{:?}", config("http://127.0.0.1:1".into(), "openai")).contains("fixture-only")
    );
    let serialized = serde_json::to_string(&config("http://127.0.0.1:1".into(), "openai")).unwrap();
    assert!(!serialized.contains("fixture-only"));
    assert!(!serialized.contains("api_key"));
    for invalid in ["", "../openai", "OpenAI", "secret/key"] {
        assert!(providers::credential_get(invalid).is_err());
        assert!(providers::credential_set(invalid, "fixture-only").is_err());
    }
}

#[test]
fn anthropic_tool_input_is_reconstructed_in_native_history() {
    let body = event(
        json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"native-call","name":"read_file","input":{}}}),
    ) + &event(
        json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}),
    ) + &event(
        json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"\"a.txt\"}"}}),
    ) + &event(json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}));
    let (address, handle) = server(body, "200 OK", "text/event-stream");
    let result = providers::complete(
        &config(address, "anthropic"),
        &[],
        "",
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        result["toolCalls"][0]["function"]["arguments"],
        "{\"path\":\"a.txt\"}"
    );
    assert_eq!(
        result["native"]["content"][0]["input"],
        json!({"path":"a.txt"})
    );
    handle.join().unwrap();
}

#[test]
fn cancellation_from_content_callback_stops_remaining_stream() {
    let body = event(json!({"choices":[{"delta":{"content":"first"}}]}))
        + &event(json!({"choices":[{"delta":{"content":"second"},"finish_reason":"stop"}]}))
        + "data: [DONE]\n\n";
    let (address, handle) = server(body, "200 OK", "text/event-stream");
    let cancel = AtomicBool::new(false);
    let mut deltas = String::new();
    let result = providers::complete(
        &config(address, "openai"),
        &[],
        "",
        |text| {
            deltas.push_str(&text);
            cancel.store(true, Ordering::Release);
        },
        &cancel,
    );
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert_eq!(deltas, "first");
    handle.join().unwrap();
}

#[test]
fn cancellation_interrupts_stalled_headers_and_stalled_body() {
    for send_headers in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut buffer = [0; 8192];
            let _ = socket.read(&mut buffer);
            if send_headers {
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: 100000\r\n\r\n").unwrap();
            }
            thread::sleep(std::time::Duration::from_millis(700));
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let trigger = cancel.clone();
        let timer = thread::spawn(move || {
            thread::sleep(std::time::Duration::from_millis(100));
            trigger.store(true, Ordering::Release);
        });
        let started = std::time::Instant::now();
        let result = providers::complete(&config(address, "openai"), &[], "", |_| {}, &cancel);
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        assert!(
            started.elapsed() < std::time::Duration::from_millis(500),
            "stalled response cancellation must drop the network future promptly"
        );
        timer.join().unwrap();
        server.join().unwrap();
    }
}
