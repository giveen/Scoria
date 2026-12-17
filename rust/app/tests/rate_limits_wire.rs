use scoria::{
    providers::{self, CompletionOptions, ProviderConfig},
    store::Store,
    usage::{self, Usage},
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-rate-wire-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn usage(&self) -> Usage {
        Usage(Store::new(self.0.clone()))
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Reply {
    status: u16,
    kind: &'static str,
    body: String,
    headers: Vec<(&'static str, &'static str)>,
    stall: bool,
}
impl Reply {
    fn new(kind: &'static str, body: String) -> Self {
        Self {
            status: 200,
            kind,
            body,
            headers: vec![
                ("x-ratelimit-remaining-requests", "12"),
                ("x-ratelimit-limit-requests", "100"),
                ("x-ratelimit-reset-requests", "1m2.5s"),
            ],
            stall: false,
        }
    }
    fn json() -> Self {
        Self::new("application/json",json!({"choices":[{"message":{"role":"assistant","content":"ready"},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":4}}).to_string())
    }
    fn sse() -> Self {
        Self::new(
            "text/event-stream",
            format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"delta":{"content":"ready"},"finish_reason":"stop"}],"usage":{"prompt_tokens":10,"completion_tokens":4}})
            ),
        )
    }
}
struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    job: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let requests = seen.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let job = thread::spawn(move || {
            let mut replies = VecDeque::from(replies);
            while !flag.load(Ordering::Acquire) {
                let (mut socket, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                socket
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
                let mut size = 0;
                loop {
                    line.clear();
                    reader.read_line(&mut line).unwrap();
                    if line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if let Some(raw) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = raw.trim().parse::<usize>().unwrap();
                        assert!(size < 1024 * 1024);
                    }
                }
                let mut body = vec![0; size];
                reader.read_exact(&mut body).unwrap();
                requests.lock().unwrap().push(
                    json!({"path":path,"body":serde_json::from_slice::<Value>(&body).unwrap()}),
                );
                let reply = replies
                    .pop_front()
                    .expect("Unexpected owned rate fixture request");
                let mut headers = format!(
                    "HTTP/1.1 {} Owned fixture\r\nContent-Type: {}\r\nConnection: close\r\n",
                    reply.status, reply.kind
                );
                for (key, value) in reply.headers {
                    headers.push_str(&format!("{key}: {value}\r\n"));
                }
                if !reply.stall {
                    headers.push_str(&format!("Content-Length: {}\r\n", reply.body.len()));
                }
                headers.push_str("\r\n");
                if socket.write_all(headers.as_bytes()).is_ok() {
                    let _ = socket.write_all(reply.body.as_bytes());
                    let _ = socket.flush();
                }
                if reply.stall {
                    while !flag.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        });
        Self {
            url,
            seen,
            stop,
            job: Some(job),
        }
    }
    fn config(&self, id: &str) -> ProviderConfig {
        ProviderConfig {
            id: id.into(),
            base_url: self.url.clone(),
            api_key: "owned-rate-fixture-key".into(),
            model: "rate-model".into(),
            ..Default::default()
        }
    }
    fn records(&self) -> Vec<Value> {
        self.seen.lock().unwrap().clone()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.job.take().unwrap().join();
    }
}
fn complete(server: &Server, id: &str, usage: Usage) -> Value {
    providers::complete_with_options(
        &server.config(id),
        &[json!({"role":"user","content":"Owned rate fixture"})],
        "",
        &CompletionOptions {
            usage: Some(usage),
            ..Default::default()
        },
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap()
}

#[test]
fn native_json_sse_and_responses_headers_reach_results_and_are_recorded_once() {
    for (id, json_mode) in [
        ("openrouter", true),
        ("openrouter", false),
        ("deepseek", true),
        ("deepseek", false),
        ("openai", false),
    ] {
        let mut reply = if json_mode {
            Reply::json()
        } else {
            Reply::sse()
        };
        if id == "openai" {
            reply.body = format!(
                "data: {}\n\ndata: {}\n\n",
                json!({"type":"response.output_text.delta","delta":"ready"}),
                json!({"type":"response.completed","response":{"usage":{"input_tokens":10,"output_tokens":4,"total_tokens":14}}})
            );
        }
        if id == "deepseek" {
            reply.headers[2].1 = "0.1";
        }
        let profile = Profile::new();
        let ledger = profile.usage();
        let server = Server::new(vec![reply]);
        let result = complete(&server, id, ledger.clone());
        assert_eq!(result["content"], "ready");
        assert_eq!(result["rateLimits"]["requests"]["left"], 12);
        assert_eq!(
            result["rateLimits"]["requests"]["resetAfterSec"],
            if id == "deepseek" { 0 } else { 63 }
        );
        let saved = ledger.read().unwrap();
        assert_eq!(saved.data["rates"][id]["requests"]["left"], 12);
        assert_eq!(
            saved.data["rates"][id]["requests"]["resetAfterSec"],
            if id == "deepseek" { 0 } else { 63 }
        );
        assert!(saved.data["rates"][id]["requests"]["at"].as_i64().unwrap() > 0);
        let totals = saved.totals(0, chrono::Local::now().date_naive());
        assert_eq!(totals[id].requests, 1.);
        assert_eq!(totals[id].tokens, 14.);
        assert_eq!(server.records().len(), 1);
    }
}

#[test]
fn source_engines_without_rate_capture_do_not_invent_it() {
    for id in ["custom", "anthropic"] {
        let reply = if id == "custom" {
            Reply::json()
        } else {
            Reply::new("text/event-stream",[json!({"type":"message_start","message":{"usage":{"input_tokens":10}}}),json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"ready"}}),json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":4}}),json!({"type":"message_stop"})].iter().map(|event|format!("data: {event}\n\n")).collect())
        };
        let profile = Profile::new();
        let ledger = profile.usage();
        let server = Server::new(vec![reply]);
        let result = complete(&server, id, ledger.clone());
        assert!(result.get("rateLimits").is_none());
        assert_eq!(ledger.read().unwrap().data["rates"], json!({}));
    }
    // Selecting a wire protocol does not change the original provider's
    // rate-reporting contract. Exercise the alternate dispatch branch too.
    for id in ["custom", "local", "basalt"] {
        let body = format!(
            "data: {}\n\ndata: {}\n\n",
            json!({"type":"response.output_text.delta","delta":"ready"}),
            json!({"type":"response.completed","response":{"usage":{"input_tokens":10,"output_tokens":4,"total_tokens":14}}})
        );
        let server = Server::new(vec![Reply::new("text/event-stream", body)]);
        let profile = Profile::new();
        let ledger = profile.usage();
        let mut config = server.config(id);
        config.kind = "responses".into();
        let result = providers::complete_with_options(
            &config,
            &[],
            "",
            &CompletionOptions {
                usage: Some(ledger.clone()),
                ..Default::default()
            },
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(result["content"], "ready");
        assert!(
            result.get("rateLimits").is_none(),
            "{id} Responses must retain source non-capture policy"
        );
        assert_eq!(ledger.read().unwrap().data["rates"], json!({}));
    }
}

#[test]
fn rate_only_results_update_without_fabricating_token_usage_or_requests() {
    let mut reply = Reply::json();
    reply.body =
        json!({"choices":[{"message":{"content":"ready"},"finish_reason":"stop"}]}).to_string();
    let server = Server::new(vec![reply]);
    let profile = Profile::new();
    let ledger = profile.usage();
    let result = complete(&server, "openrouter", ledger.clone());
    assert!(result["usage"].is_null());
    let saved = ledger.read().unwrap();
    assert!(saved.days.is_empty());
    assert_eq!(saved.data["since"], 0);
    assert_eq!(saved.data["rates"]["openrouter"]["requests"]["left"], 12);
}

#[test]
fn partial_header_sets_replace_the_provider_but_no_headers_or_failure_keep_last_rates() {
    let mut second = Reply::json();
    second.headers = vec![("x-ratelimit-remaining-tokens", "50")];
    let mut third = Reply::json();
    third.headers.clear();
    let mut fourth = Reply::json();
    fourth.status = 400;
    fourth.body = json!({"error":{"message":"Owned refusal"}}).to_string();
    let server = Server::new(vec![Reply::json(), second, third, fourth]);
    let profile = Profile::new();
    let ledger = profile.usage();
    complete(&server, "openrouter", ledger.clone());
    complete(&server, "openrouter", ledger.clone());
    let before = ledger.read().unwrap().data["rates"].clone();
    assert!(before["openrouter"].get("requests").is_none());
    assert_eq!(before["openrouter"]["tokens"]["left"], 50);
    assert_eq!(before["openrouter"]["tokens"]["limit"], 0);
    complete(&server, "openrouter", ledger.clone());
    assert_eq!(ledger.read().unwrap().data["rates"], before);
    let saved = ledger.read().unwrap().data;
    assert!(
        providers::complete_with_options(
            &server.config("openrouter"),
            &[],
            "",
            &CompletionOptions {
                usage: Some(ledger.clone()),
                ..Default::default()
            },
            |_| {},
            &AtomicBool::new(false)
        )
        .is_err()
    );
    assert_eq!(ledger.read().unwrap().data, saved);
}

#[test]
fn cancelling_a_stream_keeps_prior_rates_and_does_not_count_the_partial_reply() {
    let mut stalled = Reply::sse();
    stalled.body = format!(
        "data: {}\n\n",
        json!({"choices":[{"delta":{"content":"partial"}}],"usage":{"prompt_tokens":99,"completion_tokens":99}})
    );
    stalled.headers[0].1 = "999";
    stalled.stall = true;
    let server = Server::new(vec![Reply::json(), stalled]);
    let profile = Profile::new();
    let ledger = profile.usage();
    complete(&server, "openrouter", ledger.clone());
    let saved = ledger.read().unwrap().data;
    let config = server.config("openrouter");
    let usage = ledger.clone();
    let flag = Arc::new(AtomicBool::new(false));
    let cancelled = flag.clone();
    let heard = Arc::new(AtomicBool::new(false));
    let delta = heard.clone();
    let job = thread::spawn(move || {
        providers::complete_with_options(
            &config,
            &[],
            "",
            &CompletionOptions {
                usage: Some(usage),
                ..Default::default()
            },
            |_| {
                delta.store(true, Ordering::Release);
            },
            &cancelled,
        )
    });
    let until = Instant::now() + Duration::from_secs(2);
    while !heard.load(Ordering::Acquire) {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(5));
    }
    flag.store(true, Ordering::Release);
    assert!(
        job.join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert_eq!(ledger.read().unwrap().data, saved);
}

#[test]
fn concurrent_provider_rates_merge_with_usage_in_one_store_update() {
    let profile = Profile::new();
    let ledger = Arc::new(profile.usage());
    let mut saved = usage::blank();
    saved["untouched"] = json!("keep");
    saved["rates"]["custom"] = json!({"tokens":{"left":7,"at":1}});
    ledger.0.write("usage", &saved).unwrap();
    let day = "2027-01-02".parse().unwrap();
    let mut jobs = Vec::new();
    for provider in ["openai", "deepseek"] {
        for index in 0..5 {
            let ledger = ledger.clone();
            jobs.push(thread::spawn(move||ledger.record_response_at(provider,"rate-model","Owned model",&json!({"usage":{"prompt_tokens":2,"completion_tokens":1},"rateLimits":{"requests":{"left":index,"limit":10,"resetAfterSec":1}}}),day,1000+index).unwrap()));
        }
    }
    for job in jobs {
        job.join().unwrap();
    }
    let saved = ledger.read().unwrap();
    assert_eq!(saved.data["untouched"], "keep");
    assert_eq!(saved.data["rates"]["custom"]["tokens"]["left"], 7);
    for provider in ["openai", "deepseek"] {
        assert!(saved.data["rates"][provider]["requests"]["left"].is_number());
        assert_eq!(saved.totals(0, day)[provider].requests, 5.);
        assert_eq!(saved.totals(0, day)[provider].tokens, 15.);
    }
    let before = saved.data;
    ledger
        .rates("not-a-provider", &json!({"requests":{"left":1}}))
        .unwrap();
    assert_eq!(ledger.read().unwrap().data, before);
}
