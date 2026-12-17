use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use scoria::chatgpt::{self, AuthError, ChatGptAccount, ChatGptAuth, OAuthOptions, SecretStore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap},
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

#[derive(Default)]
struct MemoryStore {
    values: Mutex<HashMap<String, String>>,
    fail_save: AtomicBool,
    touched: Mutex<Vec<String>>,
}
impl SecretStore for MemoryStore {
    fn load(&self, namespace: &str) -> Result<Option<String>> {
        assert!(namespace.starts_with("test-"));
        self.touched.lock().unwrap().push(namespace.into());
        Ok(self.values.lock().unwrap().get(namespace).cloned())
    }
    fn save(&self, namespace: &str, value: Option<&str>) -> Result<()> {
        assert!(namespace.starts_with("test-"));
        self.touched.lock().unwrap().push(namespace.into());
        if self.fail_save.load(Ordering::Acquire) {
            bail!("fixture credential store is locked");
        }
        let mut values = self.values.lock().unwrap();
        match value {
            Some(value) => {
                values.insert(namespace.into(), value.into());
            }
            None => {
                values.remove(namespace);
            }
        }
        Ok(())
    }
}
struct Reply {
    status: u16,
    value: Value,
    delay_headers: Duration,
    delay_body: Duration,
}
impl Reply {
    fn json(status: u16, value: Value) -> Self {
        Self {
            status,
            value,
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
    fn new(mut respond: impl FnMut(&Value) -> Reply + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let recorded = requests.clone();
        let join = thread::spawn(move || {
            while !flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let mut bytes = Vec::new();
                        let mut buffer = [0; 4096];
                        let mut header_end = None;
                        loop {
                            match socket.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(n) => {
                                    bytes.extend_from_slice(&buffer[..n]);
                                    if let Some(at) =
                                        bytes.windows(4).position(|part| part == b"\r\n\r\n")
                                    {
                                        let text = String::from_utf8_lossy(&bytes[..at]);
                                        let length = text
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
                                            header_end = Some(at);
                                            break;
                                        }
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let Some(at) = header_end else {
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
                        let body = String::from_utf8_lossy(&bytes[at + 4..]).into_owned();
                        let form = reqwest::Url::parse(&format!("http://localhost/?{body}"))
                            .unwrap()
                            .query_pairs()
                            .map(|(key, value)| (key.into_owned(), json!(value.into_owned())))
                            .collect::<serde_json::Map<_, _>>();
                        let request =
                            json!({"path":path,"headers":headers,"body":body,"form":form});
                        recorded.lock().unwrap().push(request.clone());
                        let response = respond(&request);
                        let body = response.value.to_string();
                        thread::sleep(response.delay_headers);
                        let headers = format!(
                            "HTTP/1.1 {} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            response.status,
                            body.len()
                        );
                        if socket.write_all(headers.as_bytes()).is_ok() {
                            thread::sleep(response.delay_body);
                            let _ = socket.write_all(body.as_bytes());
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
    fn options(&self) -> OAuthOptions {
        OAuthOptions {
            issuer: self.url.clone(),
            usage_url: format!("{}/usage", self.url),
            callback_port: 0,
            login_timeout: Duration::from_secs(2),
            http_timeout: Duration::from_secs(2),
            linger_timeout: Duration::from_secs(2),
            allow_http_loopback_for_tests: true,
            ..OAuthOptions::default()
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
fn jwt(claims: Value) -> String {
    format!(
        "e30.{}.fixture-signature",
        URL_SAFE_NO_PAD.encode(claims.to_string())
    )
}
fn tokens() -> Value {
    json!({"access_token":jwt(json!({"https://api.openai.com/auth":{"chatgpt_account_id":"fixture-account","chatgpt_plan_type":"plus","chatgpt_compute_residency":"eu"}})),"id_token":jwt(json!({"email":"fixture@example.invalid","https://api.openai.com/auth":{"chatgpt_account_id":"fixture-account","chatgpt_plan_type":"plus","chatgpt_compute_residency":"eu"}})),"refresh_token":"fixture-refresh-secret","expires_in":3600})
}
fn expired() -> ChatGptAccount {
    chatgpt::describe_tokens(
        &tokens(),
        None,
        chrono::Utc::now().timestamp_millis() - 7_200_000,
    )
    .unwrap()
}
fn namespace() -> String {
    format!("test-{}", uuid::Uuid::new_v4())
}
fn auth(server: &Server, store: Arc<MemoryStore>, namespace: &str) -> Arc<ChatGptAuth> {
    Arc::new(ChatGptAuth::new(namespace, server.options(), store).unwrap())
}
fn callback_url(login: &chatgpt::LoginRequest, code: &str, state: Option<&str>) -> String {
    let auth = reqwest::Url::parse(&login.authorization_url).unwrap();
    let state = state.map(str::to_owned).unwrap_or_else(|| {
        auth.query_pairs()
            .find(|(name, _)| name == "state")
            .unwrap()
            .1
            .into_owned()
    });
    let mut url = reqwest::Url::parse(&login.redirect_uri).unwrap();
    url.query_pairs_mut()
        .append_pair("code", code)
        .append_pair("state", &state);
    url.into()
}
fn get(url: String) -> (u16, String) {
    let response = reqwest::blocking::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(4))
        .build()
        .unwrap()
        .get(url)
        .send()
        .unwrap();
    let status = response.status().as_u16();
    (status, response.text().unwrap())
}
#[test]
fn pkce_callback_exchanges_only_matching_state_and_persists_only_namespace() {
    let server = Server::new(|_| Reply::json(200, tokens()));
    let store = Arc::new(MemoryStore::default());
    let name = namespace();
    let auth = auth(&server, store.clone(), &name);
    assert_eq!(auth.status().unwrap(), json!({"connected":false}));
    let request = auth.begin_login().unwrap();
    let url = reqwest::Url::parse(&request.authorization_url).unwrap();
    let params = url
        .query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect::<BTreeMap<_, _>>();
    assert_eq!(url.path(), "/oauth/authorize");
    assert_eq!(params["client_id"], chatgpt::CLIENT_ID);
    assert_eq!(params["scope"], "openid profile email offline_access");
    assert_eq!(params["code_challenge_method"], "S256");
    assert_eq!(params["originator"], "openghost");
    assert_eq!(params["redirect_uri"], request.redirect_uri);
    assert_eq!(params["state"].len(), 43);
    let callback = thread::spawn({
        let url = callback_url(&request, "fixture-code", None);
        move || get(url)
    });
    let status = auth.wait_login(&AtomicBool::new(false)).unwrap();
    assert_eq!(
        status,
        json!({"connected":true,"email":"fixture@example.invalid","plan":"plus"})
    );
    let (status, html) = callback.join().unwrap();
    assert_eq!(status, 200);
    assert!(html.contains("You’re signed in"));
    assert!(!html.contains("fixture-refresh-secret"));
    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["path"], "/oauth/token");
    let form = &requests[0]["form"];
    assert_eq!(form["grant_type"], "authorization_code");
    assert_eq!(form["client_id"], chatgpt::CLIENT_ID);
    assert_eq!(form["code"], "fixture-code");
    assert_eq!(form["redirect_uri"], request.redirect_uri);
    let verifier = form["code_verifier"].as_str().unwrap();
    assert_eq!(verifier.len(), 64);
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        params["code_challenge"]
    );
    assert_eq!(store.values.lock().unwrap().len(), 1);
    assert!(store.values.lock().unwrap().contains_key(&name));
    let account = auth.credentials(&AtomicBool::new(false)).unwrap();
    assert!(!format!("{account:?}").contains("fixture-refresh-secret"));
    assert_eq!(account.responses_credentials().account, "fixture-account");
    let mut open = reqwest::Url::parse(&request.redirect_uri).unwrap();
    open.set_path("/open");
    assert_eq!(get(open.into()).0, 200);
    assert!(auth.take_open_request());
    assert!(!auth.take_open_request());
    let second = ChatGptAuth::new(&namespace(), server.options(), store.clone()).unwrap();
    assert_eq!(second.status().unwrap(), json!({"connected":false}));
    auth.logout().unwrap();
    assert!(!store.values.lock().unwrap().contains_key(&name));
}

#[test]
fn mismatched_state_oauth_denial_and_failure_html_never_exchange_codes() {
    let server = Server::new(|_| Reply::json(200, tokens()));
    let store = Arc::new(MemoryStore::default());
    let auth = auth(&server, store, &namespace());
    let request = auth.begin_login().unwrap();
    let callback = thread::spawn({
        let url = callback_url(&request, "fixture-code", Some("forged-state"));
        move || get(url)
    });
    let error = auth.wait_login(&AtomicBool::new(false)).unwrap_err();
    assert_eq!(
        error.downcast_ref::<AuthError>().unwrap().code,
        "state_mismatch"
    );
    assert_eq!(callback.join().unwrap().0, 400);
    assert!(server.requests().is_empty());
    assert_eq!(auth.view().unwrap()["error"]["code"], "state_mismatch");
    let request = auth.begin_login().unwrap();
    let mut url = reqwest::Url::parse(&callback_url(&request, "unused", None)).unwrap();
    url.query_pairs_mut()
        .append_pair("error_description", "<script>hostile()</script>");
    let callback = thread::spawn(move || get(url.into()));
    let error = auth.wait_login(&AtomicBool::new(false)).unwrap_err();
    assert_eq!(
        error.downcast_ref::<AuthError>().unwrap().code,
        "oauth_denied"
    );
    let (status, html) = callback.join().unwrap();
    assert_eq!(status, 400);
    assert!(html.contains("&lt;script&gt;hostile()&lt;/script&gt;"));
    assert!(!html.contains("<script>hostile()"));
    assert!(server.requests().is_empty());
}

#[test]
fn cancel_timeout_and_new_attempt_release_owned_callback_ports() {
    let server = Server::new(|_| Reply::json(200, tokens()));
    let store = Arc::new(MemoryStore::default());
    let reserved = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = reserved.local_addr().unwrap().port();
    drop(reserved);
    let mut options = server.options();
    options.callback_port = port;
    options.login_timeout = Duration::from_millis(100);
    let auth = Arc::new(ChatGptAuth::new(&namespace(), options, store).unwrap());
    let first = auth.begin_login().unwrap();
    assert!(first.redirect_uri.contains(&port.to_string()));
    let waiting = thread::spawn({
        let auth = auth.clone();
        move || auth.wait_login(&AtomicBool::new(false))
    });
    thread::sleep(Duration::from_millis(25));
    auth.cancel().unwrap();
    assert!(
        waiting
            .join()
            .unwrap()
            .unwrap_err()
            .downcast_ref::<AuthError>()
            .unwrap()
            .aborted
    );
    let second = auth.begin_login().unwrap();
    assert_eq!(first.redirect_uri, second.redirect_uri);
    let started = Instant::now();
    assert_eq!(
        auth.wait_login(&AtomicBool::new(false))
            .unwrap_err()
            .downcast_ref::<AuthError>()
            .unwrap()
            .code,
        "login_timeout"
    );
    assert!(started.elapsed() < Duration::from_millis(500));
    assert!(TcpListener::bind(("127.0.0.1", port)).is_ok());
}

#[test]
fn secure_store_failure_keeps_signin_disconnected_and_terminal_error_visible() {
    let server = Server::new(|_| Reply::json(200, tokens()));
    let store = Arc::new(MemoryStore::default());
    store.fail_save.store(true, Ordering::Release);
    let auth = auth(&server, store.clone(), &namespace());
    let request = auth.begin_login().unwrap();
    let callback = thread::spawn({
        let url = callback_url(&request, "fixture-code", None);
        move || get(url)
    });
    assert!(auth.wait_login(&AtomicBool::new(false)).is_err());
    let (status, html) = callback.join().unwrap();
    assert_eq!(status, 500);
    assert!(html.contains("saved securely"));
    let view = auth.view().unwrap();
    assert_eq!(view["connected"], false);
    assert_eq!(view["phase"], "error");
    assert!(
        view["error"]["message"]
            .as_str()
            .unwrap()
            .contains("locked")
    );
    assert!(store.values.lock().unwrap().is_empty());
}

#[test]
fn refresh_is_single_flight_and_preserves_metadata_and_refresh_token() {
    let server = Server::new(|_| {
        Reply::json(
            200,
            json!({"access_token":"fixture-new-access","expires_in":3600}),
        )
    });
    let store = Arc::new(MemoryStore::default());
    let name = namespace();
    let old = expired();
    store
        .save(&name, Some(&serde_json::to_string(&old).unwrap()))
        .unwrap();
    let auth = auth(&server, store.clone(), &name);
    let workers = (0..8)
        .map(|_| {
            let auth = auth.clone();
            thread::spawn(move || auth.credentials(&AtomicBool::new(false)).unwrap())
        })
        .collect::<Vec<_>>();
    for worker in workers {
        let account = worker.join().unwrap();
        assert_eq!(account.access, "fixture-new-access");
        assert_eq!(account.refresh, "fixture-refresh-secret");
        assert_eq!(account.email, "fixture@example.invalid");
        assert_eq!(account.account, "fixture-account");
        assert_eq!(account.plan, "plus");
        assert_eq!(account.residency, "");
    }
    assert_eq!(server.requests().len(), 1);
    assert_eq!(server.requests()[0]["form"]["grant_type"], "refresh_token");
    assert_eq!(
        server.requests()[0]["form"]["refresh_token"],
        "fixture-refresh-secret"
    );
    assert!(store.values.lock().unwrap()[&name].contains("fixture-new-access"));
}

#[test]
fn invalid_refresh_clears_only_its_namespace_and_transient_failure_preserves_it() {
    for status in [400, 401, 503] {
        let server = Server::new(move |_| Reply::json(status, json!({"error":"invalid_grant"})));
        let store = Arc::new(MemoryStore::default());
        let name = namespace();
        let unrelated = namespace();
        let saved = serde_json::to_string(&expired()).unwrap();
        store.save(&name, Some(&saved)).unwrap();
        store
            .save(&unrelated, Some("untouched-fixture-record"))
            .unwrap();
        let auth = auth(&server, store.clone(), &name);
        let error = auth.credentials(&AtomicBool::new(false)).unwrap_err();
        let error = error.downcast_ref::<AuthError>().unwrap();
        assert_eq!(error.status, 401);
        assert_eq!(error.code, "refresh_failed");
        assert_eq!(auth.view().unwrap()["phase"], "error");
        assert_eq!(
            store.values.lock().unwrap().contains_key(&name),
            status == 503
        );
        assert_eq!(
            store.values.lock().unwrap()[&unrelated],
            "untouched-fixture-record"
        );
    }
}

#[test]
fn logout_cancels_refresh_and_prevents_late_tokens_resurrecting_the_account() {
    let server = Server::new(|_| {
        let mut reply = Reply::json(
            200,
            json!({"access_token":"must-not-return","expires_in":3600}),
        );
        reply.delay_body = Duration::from_millis(600);
        reply
    });
    let store = Arc::new(MemoryStore::default());
    let name = namespace();
    store
        .save(&name, Some(&serde_json::to_string(&expired()).unwrap()))
        .unwrap();
    let auth = auth(&server, store.clone(), &name);
    let worker = thread::spawn({
        let auth = auth.clone();
        move || auth.credentials(&AtomicBool::new(false))
    });
    let deadline = Instant::now() + Duration::from_secs(2);
    while server.requests().is_empty() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(auth.logout().unwrap(), json!({"connected":false}));
    assert!(
        worker
            .join()
            .unwrap()
            .unwrap_err()
            .downcast_ref::<AuthError>()
            .unwrap()
            .aborted
    );
    assert!(!store.values.lock().unwrap().contains_key(&name));
    assert_eq!(auth.status().unwrap(), json!({"connected":false}));
}

#[test]
fn token_exchange_cancel_and_timeout_are_bounded_and_do_not_save_accounts() {
    for cancel_request in [false, true] {
        let server = Server::new(|_| {
            let mut reply = Reply::json(200, tokens());
            reply.delay_headers = Duration::from_millis(600);
            reply
        });
        let store = Arc::new(MemoryStore::default());
        let mut options = server.options();
        options.http_timeout = if cancel_request {
            Duration::from_secs(2)
        } else {
            Duration::from_millis(100)
        };
        let auth = Arc::new(ChatGptAuth::new(&namespace(), options, store.clone()).unwrap());
        let request = auth.begin_login().unwrap();
        let callback = thread::spawn({
            let url = callback_url(&request, "fixture-code", None);
            move || get(url)
        });
        let flag = Arc::new(AtomicBool::new(false));
        let trigger = if cancel_request {
            Some(thread::spawn({
                let flag = flag.clone();
                move || {
                    thread::sleep(Duration::from_millis(80));
                    flag.store(true, Ordering::Release);
                }
            }))
        } else {
            None
        };
        let started = Instant::now();
        let error = auth.wait_login(&flag).unwrap_err();
        assert!(started.elapsed() < Duration::from_millis(400));
        let error = error.downcast_ref::<AuthError>().unwrap();
        if cancel_request {
            assert!(error.aborted);
        } else {
            assert_eq!(error.code, "network");
        }
        callback.join().unwrap();
        if let Some(trigger) = trigger {
            trigger.join().unwrap();
        }
        assert!(store.values.lock().unwrap().is_empty());
        assert_eq!(auth.status().unwrap()["connected"], false);
    }
}

#[test]
fn usage_windows_credits_and_account_headers_match_the_reference() {
    let body = json!({"plan_type":"pro","rate_limit":{"limit_reached":true,"primary_window":{"limit_window_seconds":18000,"used_percent":120,"reset_at":2000000000},"secondary_window":{"limit_window_seconds":604800,"used_percent":-4,"reset_after_seconds":20}},"additional_rate_limits":[{"limit_name":"Reasoning","rate_limit":{"primary_window":{"limit_window_seconds":3600,"used_percent":25,"reset_after_seconds":5}}},{"limit_name":"Empty","rate_limit":{}}],"credits":{"has_credits":true,"balance":12.5}});
    let copy = body.clone();
    let server = Server::new(move |_| Reply::json(200, copy.clone()));
    let store = Arc::new(MemoryStore::default());
    let name = namespace();
    let account =
        chatgpt::describe_tokens(&tokens(), None, chrono::Utc::now().timestamp_millis()).unwrap();
    store
        .save(&name, Some(&serde_json::to_string(&account).unwrap()))
        .unwrap();
    let auth = auth(&server, store, &name);
    let limits = auth.limits(&AtomicBool::new(false)).unwrap();
    assert_eq!(limits["plan"], "pro");
    assert_eq!(limits["windows"][0]["used"], 100.0);
    assert_eq!(limits["windows"][1]["used"], 0.0);
    assert_eq!(limits["models"].as_array().unwrap().len(), 1);
    assert_eq!(limits["credits"]["balance"], "12.5");
    let request = &server.requests()[0];
    assert_eq!(request["path"], "/usage");
    assert_eq!(request["headers"]["chatgpt-account-id"], "fixture-account");
    assert_eq!(request["headers"]["originator"], "openghost");
    assert!(
        request["headers"]["authorization"]
            .as_str()
            .unwrap()
            .starts_with("Bearer ")
    );
    let normalized = chatgpt::normalize_limits(&body, &account, 1000000);
    assert_eq!(normalized["windows"][1]["resets"], 1020000.0);
    assert_eq!(
        chatgpt::normalize_limits(&json!({"credits":{"unlimited":true}}), &account, 0)["credits"],
        json!({"unlimited":true})
    );
}

#[test]
fn jwt_metadata_refresh_precedence_matches_actual_original_describe() {
    let module = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../desktop/chatgpt.js");
    let script = r#"let s='';process.stdin.on('data',b=>s+=b);process.stdin.on('end',()=>{const x=JSON.parse(s),fs=require('fs'),vm=require('vm');const fakeDate=class extends Date{static now(){return x.now}};const box={require:n=>n==='electron'?{app:{},safeStorage:{},shell:{}}:require(n),module:{exports:{}},Buffer,console,Date:fakeDate};vm.runInNewContext(fs.readFileSync(process.argv[2],'utf8')+'\nmodule.exports.describe=describe;',box);process.stdout.write(JSON.stringify(box.module.exports.describe(x.tokens,x.previous)))})"#;
    let script_path = std::env::temp_dir().join(format!(
        "scoria-chatgpt-reference-{}.cjs",
        uuid::Uuid::new_v4()
    ));
    fs::write(&script_path, script).unwrap();
    let previous = expired();
    for token in [
        tokens(),
        json!({"access_token":jwt(json!({"chatgpt_compute_residency":"no_constraint","https://api.openai.com/auth":{"chatgpt_account_id":"access-account"}})),"expires_in":12}),
        json!({"access_token":"opaque-access","refresh_token":"rotated-refresh","expires_in":0}),
    ] {
        let mut child = Command::new("node")
            .arg(&script_path)
            .arg(&module)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let payload = json!({"tokens":token,"previous":previous,"now":1700000000000i64});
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
        let original: Value = serde_json::from_slice(&output.stdout).unwrap();
        let native = chatgpt::describe_tokens(&token, Some(&previous), 1700000000000).unwrap();
        assert_eq!(serde_json::to_value(&native).unwrap(), original);
    }
    fs::remove_file(script_path).unwrap();
}

#[test]
fn invalid_endpoints_namespaces_and_busy_callback_ports_fail_before_signin() {
    let store = Arc::new(MemoryStore::default());
    let options = OAuthOptions {
        issuer: "http://example.invalid".into(),
        ..Default::default()
    };
    assert!(ChatGptAuth::new(&namespace(), options, store.clone()).is_err());
    assert!(ChatGptAuth::new("", OAuthOptions::default(), store.clone()).is_err());
    assert!(!OAuthOptions::default().allow_http_loopback_for_tests);
    assert_eq!(OAuthOptions::default().callback_port, 1455);
    let server = Server::new(|_| Reply::json(200, tokens()));
    let ipv4 = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = ipv4.local_addr().unwrap().port();
    let _ipv6 = TcpListener::bind(("::1", port)).ok();
    let mut options = server.options();
    options.callback_port = port;
    let auth = ChatGptAuth::new(&namespace(), options, store).unwrap();
    let error = auth.begin_login().unwrap_err();
    assert_eq!(
        error.downcast_ref::<AuthError>().unwrap().code,
        "callback_port_busy"
    );
    assert!(server.requests().is_empty());
}
