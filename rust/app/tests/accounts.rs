use scoria::{
    accounts::{self, AccountError, AccountOptions},
    providers::ProviderConfig,
};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    fs,
    io::{Read, Write},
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
struct Server {
    url: String,
    requests: Arc<Mutex<Vec<Value>>>,
    stop: Arc<AtomicBool>,
    job: Option<thread::JoinHandle<()>>,
}
impl Server {
    fn new(replies: Vec<Value>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let output = requests.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let end = stop.clone();
        let job = thread::spawn(move || {
            let mut replies = VecDeque::from(replies);
            while !end.load(Ordering::Acquire) {
                let (mut connection, _) = match listener.accept() {
                    Ok(pair) => pair,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                        continue;
                    }
                    Err(error) => panic!("{error}"),
                };
                connection
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut buffer = [0; 1024];
                while !bytes.windows(4).any(|end| end == b"\r\n\r\n") && bytes.len() < 16384 {
                    match connection.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => bytes.extend_from_slice(&buffer[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&bytes);
                let mut lines = text.lines();
                let first = lines
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .collect::<Vec<_>>();
                let headers = lines
                    .filter_map(|line| line.split_once(':'))
                    .map(|(key, value)| (key.to_ascii_lowercase(), json!(value.trim())))
                    .collect::<serde_json::Map<_, _>>();
                output
                    .lock()
                    .unwrap()
                    .push(json!({"method":first.first(),"path":first.get(1),"headers":headers}));
                let reply = replies.pop_front().unwrap_or(
                    json!({"status":500,"body":{"message":"Unexpected owned fixture request"}}),
                );
                if let Some(ms) = reply["delay"].as_u64() {
                    let until = Instant::now() + Duration::from_millis(ms);
                    while Instant::now() < until && !end.load(Ordering::Acquire) {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
                if reply["network"] == true {
                    continue;
                }
                let body = if reply["invalid"] == true {
                    "{invalid".into()
                } else if let Some(size) = reply["bytes"].as_u64() {
                    "x".repeat(size as usize)
                } else {
                    reply["body"].to_string()
                };
                let status = reply["status"].as_u64().unwrap_or(200);
                let location = reply["location"]
                    .as_str()
                    .map(|s| format!("Location: {s}\r\n"))
                    .unwrap_or_default();
                let header = format!(
                    "HTTP/1.1 {status} Owned fixture\r\nContent-Length: {}\r\nContent-Type: application/json\r\n{location}Connection: close\r\n\r\n",
                    body.len()
                );
                if connection.write_all(header.as_bytes()).is_ok() {
                    let _ = connection.write_all(body.as_bytes());
                }
            }
        });
        Self {
            url,
            requests,
            stop,
            job: Some(job),
        }
    }
    fn records(&self) -> Vec<Value> {
        self.requests.lock().unwrap().clone()
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.job.take().unwrap().join();
    }
}
fn config(provider: &str, key: &str) -> ProviderConfig {
    ProviderConfig {
        id: provider.into(),
        api_key: key.into(),
        ..Default::default()
    }
}
fn options(server: &Server, provider: &str) -> AccountOptions {
    AccountOptions {
        api_url: Some(format!(
            "{}{}",
            server.url,
            if matches!(provider, "openai" | "openrouter") {
                "/v1"
            } else {
                ""
            }
        )),
        now: Some("2027-01-02T03:04:05Z".parse().unwrap()),
        timeout: Duration::from_secs(2),
    }
}
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .into()
}

#[test]
fn actual_original_account_results_match_owned_loopback_requests() {
    let cases = json!([
        {"provider":"openai","key":"fixture-key","responses":[{"status":200,"body":{"total_available":12,"total_granted":20,"total_used":8}}]},
        {"provider":"openai","key":"fixture-key","responses":[{"status":403,"body":{}},{"status":200,"body":{"data":[{"amount":{"value":1.25}},{"amount":{"value":"not numeric"}},{"amount":{"value":2}}]}}]},
        {"provider":"openai","key":"fixture-key","responses":[{"status":200,"body":{"total_available":"12"}},{"status":200,"body":{"data":[{"amount":{"value":0}}]}}]},
        {"provider":"openai","key":"fixture-key","responses":[{"status":200,"invalid":true},{"status":401,"body":{}}]},
        {"provider":"anthropic","key":"fixture-key","responses":[{"status":200,"body":{"data":[{"amount":2,"nested":{"cost_usd":1.5},"cost":"ignored"},{"other":[{"amount":3}]}]}}]},
        {"provider":"anthropic","key":"fixture-key","responses":[{"status":403,"body":{}}]},
        {"provider":"anthropic","key":"fixture-key","responses":[{"status":200,"body":{"data":null,"amount":4}}]},
        {"provider":"anthropic","key":"fixture-key","responses":[{"status":200,"body":{"amount":1,"nested":{"amount":10000000000000000.0,"other":{"cost":-10000000000000000.0}}}}]},
        {"provider":"anthropic","key":"fixture-key","responses":[{"status":200,"body":{"10":{"amount":1},"2":{"amount":10000000000000000.0},"3":{"amount":-10000000000000000.0}}}]},
        {"provider":"deepseek","key":"fixture-key","responses":[{"status":200,"body":{"balance_infos":[{"currency":"USD","total_balance":"2.75"},{"currency":"CNY","total_balance":"bad"},{"currency":"","total_balance":999},{"currency":"USD","total_balance":true},{"currency":"USD","total_balance":"0x10"},{"currency":"USD","total_balance":"Infinity"}]}}]},
        {"provider":"openrouter","key":"fixture-key","responses":[{"status":200,"body":{"data":{"is_free_tier":true,"limit_remaining":5,"usage":0}}}]},
        {"provider":"openrouter","key":"fixture-key","responses":[{"status":200,"body":{"data":{"is_free_tier":"true","limit_remaining":"5","usage":3.25}}}]},
        {"provider":"opencode-go","key":"fixture-key","responses":[{"status":404,"body":{}},{"status":200,"body":{"plan":"Go","used":"10","limit":20,"remaining":"10"}}]},
        {"provider":"opencode-go","key":"fixture-key","responses":[{"status":403,"body":{}},{"status":200,"body":{"plan":"must not reach"}}]},
        {"provider":"opencode-go","key":"fixture-key","responses":[{"status":200,"body":{"used":5,"data":{"plan":" Nested ","usage":"0x10","allowance":"32","balance":"0b10000"}}}]},
        {"provider":"opencode-go","key":"fixture-key","responses":[{"status":200,"body":{"data":{},"usage":{"plan":"must not choose later object"}}}]},
        {"provider":"opencode-go","key":"fixture-key","responses":[{"status":200,"body":{"plan":"only-plan","used":false,"remaining":"Infinity"}}]},
        {"provider":"opencode-go","key":"fixture-key","responses":[{"status":404,"body":{}},{"status":404,"body":{}}]},
        {"provider":"copilot","key":"fixture-key","responses":[{"status":200,"body":{"token":"fixture-exchanged-token"}},{"status":200,"body":{"quota_snapshots":{"premium_interactions":{"entitlement":100,"remaining":75}}}}]},
        {"provider":"copilot","key":"fixture-key","responses":[{"status":200,"body":{"token":"fixture-exchanged-token"}},{"status":200,"body":{"premium_interactions":{"limit_allowance":20,"allowed":99,"used":2,"remaining":18}}}]},
        {"provider":"copilot","key":"fixture-key","responses":[{"status":401,"body":{}}]},
        {"provider":"copilot","key":"fixture-key","responses":[{"status":200,"body":{"token":"fixture-exchanged-token"}},{"status":200,"body":{"premium_interactions":{"entitlement":"100","used":"5"}}}]},
        {"provider":"copilot","key":"","responses":[]},
        {"provider":"opencode","key":"fixture-key","responses":[]},
        {"provider":"deepseek","key":"fixture-key","responses":[{"status":200,"invalid":true}]},
        {"provider":"deepseek","key":"fixture-key","responses":[{"status":200,"body":{"balance_infos":{}}}]},
        {"provider":"openrouter","key":"fixture-key","responses":[{"status":200,"body":null}]},
        {"provider":"opencode-go","key":"fixture-key","responses":[{"status":200,"invalid":true}]},
        {"provider":"copilot","key":"fixture-key","responses":[{"status":200,"invalid":true}]}
    ]);
    let dir = std::env::temp_dir().join(format!(
        "scoria-accounts-reference-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir(&dir).unwrap();
    let input = dir.join("input.json");
    fs::write(
        &input,
        json!({"now":"2027-01-02T03:04:05Z","cases":cases}).to_string(),
    )
    .unwrap();
    let output = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/accounts.cjs"
        ))
        .arg(root())
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reference: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    fs::remove_dir_all(dir).unwrap();
    for (index, test) in cases.as_array().unwrap().iter().enumerate() {
        let provider = test["provider"].as_str().unwrap();
        let server = Server::new(test["responses"].as_array().unwrap().clone());
        let native = accounts::account_with_options(
            &config(provider, test["key"].as_str().unwrap()),
            &options(&server, provider),
            &AtomicBool::new(false),
        );
        if reference[index]["error"].is_null() {
            assert_eq!(
                native.unwrap().unwrap_or(Value::Null),
                reference[index]["value"],
                "provider={provider} case={index}"
            );
        } else {
            assert!(
                native.is_err(),
                "actual source rejected malformed case{index}"
            );
        }
        let records = server.records();
        assert_eq!(
            records.len(),
            reference[index]["calls"].as_array().unwrap().len(),
            "request count case{index}"
        );
        for (native, original) in records
            .iter()
            .zip(reference[index]["calls"].as_array().unwrap())
        {
            let source = reqwest::Url::parse(original["url"].as_str().unwrap()).unwrap();
            let expected = source
                .query()
                .map(|q| format!("{}?{q}", source.path()))
                .unwrap_or_else(|| source.path().into());
            if provider == "anthropic" {
                assert!(
                    native["path"]
                        .as_str()
                        .unwrap()
                        .starts_with("/v1/organizations/costs_report?start_date=")
                );
            } else {
                assert_eq!(native["path"], expected, "path case{index}");
            }
            for (header, value) in original["headers"].as_object().unwrap() {
                assert_eq!(
                    native["headers"][header.to_ascii_lowercase()],
                    *value,
                    "header {header} case{index}"
                );
            }
            assert_eq!(native["method"], "GET");
        }
    }
}

#[test]
fn denial_errors_redact_keys_and_no_redirect_can_forward_credentials() {
    let server = Server::new(vec![
        json!({"status":402,"body":{"error":{"message":"Provider returned error","type":"quota","metadata":{"raw":"fixture-key refused by owned provider"}}}}),
    ]);
    let error = accounts::account_with_options(
        &config("openrouter", "fixture-key"),
        &options(&server, "openrouter"),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    let error = error.downcast_ref::<AccountError>().unwrap();
    assert_eq!(error.status, 402);
    assert_eq!(error.code, "quota");
    assert!(!error.message.contains("fixture-key"));
    assert!(error.message.contains("[redacted]"));
    let destination = Server::new(vec![]);
    let server = Server::new(vec![
        json!({"status":302,"location":destination.url,"body":{}}),
    ]);
    let error = accounts::account_with_options(
        &config("openrouter", "fixture-key"),
        &options(&server, "openrouter"),
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert_eq!(error.downcast_ref::<AccountError>().unwrap().status, 302);
    assert!(destination.records().is_empty());
    let mut bad = options(&server, "openrouter");
    bad.api_url = Some("http://user:secret@127.0.0.1:2".into());
    assert!(
        accounts::account_with_options(
            &config("openrouter", "fixture-key"),
            &bad,
            &AtomicBool::new(false)
        )
        .unwrap_err()
        .to_string()
        .contains("embedded credentials")
    );
}

#[test]
fn stalled_reads_cancel_and_total_deadlines_and_json_size_are_bounded() {
    let server = Server::new(vec![json!({"status":200,"delay":1000,"body":{}})]);
    let settings = options(&server, "deepseek");
    let flag = Arc::new(AtomicBool::new(false));
    let cancel = flag.clone();
    let job = thread::spawn(move || {
        accounts::account_with_options(&config("deepseek", "fixture-key"), &settings, &cancel)
    });
    let until = Instant::now() + Duration::from_secs(1);
    while server.records().is_empty() {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(5));
    }
    let start = Instant::now();
    flag.store(true, Ordering::Release);
    assert!(
        job.join()
            .unwrap()
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    assert!(start.elapsed() < Duration::from_millis(300));
    drop(server);
    let server = Server::new(vec![json!({"status":200,"delay":1000,"body":{}})]);
    let mut settings = options(&server, "deepseek");
    settings.timeout = Duration::from_millis(50);
    let start = Instant::now();
    assert!(
        accounts::account_with_options(
            &config("deepseek", "fixture-key"),
            &settings,
            &AtomicBool::new(false)
        )
        .unwrap_err()
        .to_string()
        .contains("timed out")
    );
    assert!(start.elapsed() < Duration::from_millis(500));
    drop(server);
    let server = Server::new(vec![json!({"status":200,"bytes":17*1024*1024})]);
    assert!(
        accounts::account_with_options(
            &config("deepseek", "fixture-key"),
            &options(&server, "deepseek"),
            &AtomicBool::new(false)
        )
        .unwrap_err()
        .to_string()
        .contains("16 MiB")
    );
}

#[test]
fn no_credentials_or_unsupported_provider_has_no_external_side_effects() {
    for provider in [
        "openai",
        "anthropic",
        "deepseek",
        "openrouter",
        "opencode-go",
        "copilot",
        "opencode",
        "basalt",
    ] {
        assert!(
            accounts::account(&config(provider, ""), &AtomicBool::new(false))
                .unwrap()
                .is_none()
        );
    }
    assert!(
        accounts::account(&config("copilot", ""), &AtomicBool::new(true))
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    let server = Server::new(vec![]);
    assert!(
        accounts::account_with_options(
            &config("deepseek", "not a valid key"),
            &options(&server, "deepseek"),
            &AtomicBool::new(false)
        )
        .is_err()
    );
    assert!(server.records().is_empty());
}

#[test]
fn malformed_successful_accounts_are_errors_instead_of_empty_authoritative_figures() {
    for provider in ["deepseek", "openrouter"] {
        for response in [
            json!({"status":200,"invalid":true}),
            json!({"status":200,"body":null}),
        ] {
            let server = Server::new(vec![response]);
            assert!(
                accounts::account_with_options(
                    &config(provider, "fixture-key"),
                    &options(&server, provider),
                    &AtomicBool::new(false)
                )
                .unwrap_err()
                .to_string()
                .contains("invalid")
            );
        }
    }
    let server = Server::new(vec![
        json!({"status":200,"body":{"balance_infos":{"currency":"USD"}}}),
    ]);
    assert!(
        accounts::account_with_options(
            &config("deepseek", "fixture-key"),
            &options(&server, "deepseek"),
            &AtomicBool::new(false)
        )
        .is_err()
    );
}
