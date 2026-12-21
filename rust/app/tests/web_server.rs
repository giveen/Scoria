//! Native LAN web access: Source static rules, WebSocket bridge protocol,
//! Origin/Host validation, persistence, uploads and channel parity.
use base64::Engine;
use scoria::{
    store::Store,
    web_server::{
        Bridge, CHANNELS, MAX_HEADER, SENDS, SHIM_PATH, SUBS, WS_PATH, WebServer, register_keys,
        register_store, serve_path, shim_code,
    },
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket, http::Request};

struct Fixture {
    base: PathBuf,
    root: PathBuf,
    profile: PathBuf,
    store: Store,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("scoria-web-{name}-{}", uuid::Uuid::new_v4()));
        let root = base.join("app");
        let profile = base.join("profile");
        fs::create_dir_all(root.join("src/ui")).unwrap();
        fs::create_dir_all(root.join("desktop")).unwrap();
        fs::create_dir_all(root.join("whats-new")).unwrap();
        fs::create_dir_all(&profile).unwrap();
        fs::write(
            root.join("index.html"),
            "<html><body><script src=\"src/ui/script.js\"></script></body></html>",
        )
        .unwrap();
        fs::write(root.join("quick-photo.html"), "<html>quick</html>").unwrap();
        fs::write(root.join("src/ui/script.js"), "console.log(1)").unwrap();
        fs::write(root.join("whats-new/notes.txt"), "notes").unwrap();
        fs::write(root.join("desktop/main.js"), "secret").unwrap();
        fs::write(root.join("desktop/icon.png"), b"png-bytes").unwrap();
        fs::write(base.join("outside.txt"), "outside").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(base.join("outside.txt"), root.join("src/escape.txt")).unwrap();
        let store = Store::new(profile.join("store"));
        Self {
            base,
            root,
            profile,
            store,
        }
    }
    fn bridge(&self) -> Arc<Bridge> {
        let bridge = Arc::new(Bridge::new());
        register_store(&bridge, self.store.clone());
        register_keys(&bridge, self.store.clone());
        bridge
    }
    fn server(&self, port: u16) -> WebServer {
        let bridge = self.bridge();
        let shim = Arc::new(|| scoria::web_server::ShimState {
            keys: json!({"openai":"sk-test"}),
            plaintext: false,
        });
        WebServer::new_with_port(self.root.clone(), self.profile.clone(), bridge, shim, port)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn http(address: &str, method: &str, path: &str) -> (u16, HashMap<String, String>, Vec<u8>) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response header terminator");
    let header = String::from_utf8_lossy(&response[..split]).to_string();
    let mut lines = header.split("\r\n");
    let status = lines
        .next()
        .unwrap()
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    (status, headers, response[split + 4..].to_vec())
}

fn ws_connect(address: &str, origin: Option<&str>) -> Result<WebSocket<TcpStream>, String> {
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut builder = Request::builder()
        .uri(format!("ws://{address}{WS_PATH}"))
        .header("Host", address)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==");
    if let Some(origin) = origin {
        builder = builder.header("Origin", origin);
    }
    let request = builder.body(()).unwrap();
    tungstenite::client(request, stream)
        .map(|(socket, _)| socket)
        .map_err(|error| error.to_string())
}

fn raw_upgrade(address: &str, path: &str, origin: Option<&str>, key: bool) -> String {
    let mut stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut request = format!(
        "GET {path} HTTP/1.1\r\nHost: {address}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n"
    );
    if key {
        request.push_str("Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n");
    }
    if let Some(origin) = origin {
        request.push_str(&format!("Origin: {origin}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = [0u8; 1024];
    let read = stream.read(&mut response).unwrap_or(0);
    String::from_utf8_lossy(&response[..read]).to_string()
}

struct Client {
    socket: WebSocket<TcpStream>,
    inbox: Vec<Value>,
    next: u64,
    events: Arc<Mutex<Vec<Value>>>,
    read_ping: bool,
}

impl Client {
    fn connect(address: &str) -> Self {
        let socket = ws_connect(address, None).expect("websocket handshake");
        Self {
            socket,
            inbox: Vec::new(),
            next: 1,
            events: Arc::new(Mutex::new(Vec::new())),
            read_ping: true,
        }
    }
    fn drain(&mut self, wait: Duration) {
        let deadline = Instant::now() + wait;
        loop {
            if Instant::now() >= deadline {
                break;
            }
            let timeout = deadline.saturating_duration_since(Instant::now());
            self.socket
                .get_mut()
                .set_read_timeout(Some(timeout.max(Duration::from_millis(10))))
                .unwrap();
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    if let Ok(value) = serde_json::from_str::<Value>(text.as_str()) {
                        self.inbox.push(value);
                    }
                }
                Ok(Message::Ping(_)) => {
                    if self.read_ping {
                        self.events.lock().unwrap().push(json!({"ping": true}));
                    }
                }
                Ok(_) => {}
                Err(tungstenite::Error::Io(error))
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => break,
            }
        }
    }
    fn ask(&mut self, channel: &str, args: Value) -> Value {
        let id = self.next;
        self.next += 1;
        let message = json!({"t": "invoke", "id": id, "channel": channel, "args": args});
        self.socket
            .send(Message::text(message.to_string()))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(index) = self.inbox.iter().position(|item| {
                item.get("t") == Some(&json!("result")) && item.get("id") == Some(&json!(id))
            }) {
                return self.inbox.remove(index);
            }
            assert!(Instant::now() < deadline, "no result for {channel}");
            self.drain(Duration::from_millis(50));
        }
    }
    fn wait_for(&mut self, condition: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(index) = self.inbox.iter().position(&condition) {
                return self.inbox.remove(index);
            }
            assert!(Instant::now() < deadline, "expected event not received");
            self.drain(Duration::from_millis(50));
        }
    }
}

fn extract_pairs(source: &str, marker: &str) -> Vec<(String, String)> {
    let start = source.find(marker).expect("source table marker");
    let block = &source[start..];
    let end = block.find("};").expect("source table end");
    let block = &block[..end];
    let bytes = block.as_bytes();
    let mut pairs = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'\'' {
            index += 1;
            continue;
        }
        let key_start = index + 1;
        let Some(key_end) = block[key_start..].find('\'') else {
            break;
        };
        let key = &block[key_start..key_start + key_end];
        let after_key = key_start + key_end + 1;
        let rest = &block[after_key..];
        let Some(colon) = rest.find(':') else {
            break;
        };
        let value_part = &rest[colon + 1..];
        let Some(open) = value_part.find('\'') else {
            break;
        };
        let value_start = after_key + colon + 1 + open + 1;
        let Some(close) = block[value_start..].find('\'') else {
            break;
        };
        let value = &block[value_start..value_start + close];
        pairs.push((key.to_owned(), value.to_owned()));
        index = value_start + close + 1;
    }
    pairs
}

fn rust_pairs(table: &[(&str, &str)]) -> Vec<(String, String)> {
    table
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

#[test]
fn source_channel_tables_match_the_native_shim() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let source = fs::read_to_string(manifest.join("../../desktop/web-server.js")).unwrap();
    assert_eq!(
        extract_pairs(&source, "const CHANNELS = {"),
        rust_pairs(CHANNELS)
    );
    assert_eq!(extract_pairs(&source, "const SENDS = {"), rust_pairs(SENDS));
    assert_eq!(extract_pairs(&source, "const SUBS = {"), rust_pairs(SUBS));
    let shim = shim_code(&json!({
        "platform": "linux",
        "languages": ["en"],
        "keys": {"openai": "sk-test"},
        "plaintext": false,
        "split": false,
    }));
    assert!(shim.contains("window.openghost"));
    assert!(shim.contains("\"quickChat.get\":\"quick:get\""));
    assert!(shim.contains("\"store.onChange\":\"store:changed\""));
    assert!(shim.contains("put('webUpload'"));
    assert!(shim.contains("CONFIG.keys[provider] = key"));
}

#[test]
fn static_rules_refuse_traversal_main_code_and_escaping_links() {
    let fixture = Fixture::new("static");
    assert_eq!(
        serve_path(&fixture.root, "/"),
        Some(fixture.root.join("index.html"))
    );
    assert_eq!(
        serve_path(&fixture.root, "/src/ui/script.js"),
        Some(fixture.root.join("src/ui/script.js"))
    );
    assert_eq!(
        serve_path(&fixture.root, "/favicon.ico"),
        Some(fixture.root.join("desktop/icon.png"))
    );
    assert_eq!(serve_path(&fixture.root, "/desktop/main.js"), None);
    assert_eq!(serve_path(&fixture.root, "/src/../desktop/main.js"), None);
    assert_eq!(serve_path(&fixture.root, "/%2e%2e/outside.txt"), None);
    assert_eq!(serve_path(&fixture.root, "/outside.txt"), None);
    assert!(serve_path(&fixture.root, "/src/escape.txt").is_some());
    assert_eq!(serve_path(&fixture.root, "/index.html%00"), None);
    assert_eq!(serve_path(&fixture.root, "/src\\ui"), None);

    let server = fixture.server(0);
    let status = server.set_enabled(true).unwrap();
    assert_eq!(status["running"], true);
    let port = status["port"].as_u64().unwrap();
    let address = format!("127.0.0.1:{port}");

    let (code, headers, body) = http(&address, "GET", "/");
    assert_eq!(code, 200);
    let text = String::from_utf8(body).unwrap();
    let shim_at = text.find("/__web/shim.js").unwrap();
    let script_at = text.find("src/ui/script.js").unwrap();
    assert!(shim_at < script_at);
    assert_eq!(headers["content-type"], "text/html; charset=utf-8");
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(headers["cache-control"], "no-cache");

    let (code, headers, body) = http(&address, "GET", "/src/ui/script.js");
    assert_eq!(code, 200);
    assert_eq!(body, b"console.log(1)");
    assert_eq!(headers["content-type"], "text/javascript; charset=utf-8");
    assert_eq!(http(&address, "GET", "/quick-photo.html").0, 200);
    assert_eq!(http(&address, "GET", "/whats-new/notes.txt").0, 200);
    let (code, _, body) = http(&address, "GET", "/favicon.ico");
    assert_eq!(code, 200);
    assert_eq!(body, b"png-bytes");
    assert_eq!(http(&address, "GET", "/desktop/main.js").0, 404);
    assert_eq!(http(&address, "GET", "/src/../desktop/main.js").0, 404);
    assert_eq!(http(&address, "GET", "/src/escape.txt").0, 404);
    assert_eq!(http(&address, "GET", "/missing").0, 404);
    assert_eq!(http(&address, "POST", "/").0, 405);

    let (code, headers, body) = http(&address, "HEAD", "/src/ui/script.js");
    assert_eq!(code, 200);
    assert_eq!(body.len(), 0);
    assert_eq!(headers["content-length"], "14");

    let (code, headers, body) = http(&address, "GET", SHIM_PATH);
    assert_eq!(code, 200);
    assert_eq!(headers["content-type"], "text/javascript; charset=utf-8");
    assert_eq!(headers["cache-control"], "no-store");
    let shim = String::from_utf8(body).unwrap();
    assert!(shim.contains("window.openghost"));
    assert!(shim.contains("\"openai\":\"sk-test\""));
    assert!(shim.contains("\"llm:models\""));

    // A request larger than the header bound is rejected without consuming more.
    let mut stream = TcpStream::connect(&address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let filler = "a".repeat(MAX_HEADER + 32);
    let _ = stream.write_all(format!("GET /{filler} HTTP/1.1\r\nHost: x\r\n").as_bytes());
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    let head = String::from_utf8_lossy(&response);
    assert!(head.is_empty() || head.starts_with("HTTP/1.1 400"));

    server.set_enabled(false).unwrap();
    assert!(TcpStream::connect(&address).is_err());
}

#[test]
fn websocket_bridge_round_trips_calls_events_bytes_and_uploads() {
    let fixture = Fixture::new("bridge");
    let bridge = fixture.bridge();
    let fired = Arc::new(AtomicUsize::new(0));
    let fired_handler = fired.clone();
    bridge.register("test:echo", |args, _sink| Ok(Value::Array(args.to_vec())));
    bridge.register("test:fail", |_args, _sink| anyhow::bail!("boom"));
    bridge.register("test:broadcast", move |_args, sink| {
        fired_handler.fetch_add(1, Ordering::SeqCst);
        sink("test:event", vec![json!({"n": 1})]);
        Ok(json!({"sent": true}))
    });
    let shim = Arc::new(|| scoria::web_server::ShimState {
        keys: json!({"openai":"sk-test"}),
        plaintext: true,
    });
    let server = WebServer::new_with_port(
        fixture.root.clone(),
        fixture.profile.clone(),
        bridge,
        shim,
        0,
    );
    server.set_intervals(Duration::from_millis(120), Duration::from_secs(5));
    let status = server.set_enabled(true).unwrap();
    let port = status["port"].as_u64().unwrap();
    let address = format!("127.0.0.1:{port}");

    // Origin must match the Host header, and a key is required.
    let rejected = raw_upgrade(&address, WS_PATH, Some("http://evil.test"), true);
    assert!(rejected.starts_with("HTTP/1.1 403"), "{rejected}");
    let missing_key = raw_upgrade(&address, WS_PATH, None, false);
    assert!(
        missing_key.starts_with("HTTP/1.1 400") || missing_key.starts_with("HTTP/1.1 403"),
        "{missing_key}"
    );
    let wrong_path = raw_upgrade(&address, "/wrong", None, true);
    assert!(
        wrong_path.starts_with("HTTP/1.1 404") || wrong_path.is_empty(),
        "{wrong_path}"
    );
    let matching = raw_upgrade(&address, WS_PATH, Some(&format!("http://{address}")), true);
    assert!(matching.starts_with("HTTP/1.1 101"), "{matching}");

    let mut client = Client::connect(&address);
    let echo = client.ask("test:echo", json!([{"$bytes":"aGk="}, "two"]));
    assert_eq!(echo["ok"], true);
    assert_eq!(echo["value"][0], json!({"$bytes":"aGk="}));
    assert_eq!(echo["value"][1], json!("two"));

    let failed = client.ask("test:fail", json!([]));
    assert_eq!(failed["ok"], false);
    assert_eq!(failed["message"], "boom");
    let missing = client.ask("llm:start", json!([]));
    assert_eq!(missing["ok"], false);
    assert_eq!(missing["message"], "No handler for llm:start");

    let broadcast = client.ask("test:broadcast", json!([]));
    assert_eq!(broadcast["ok"], true);
    assert_eq!(fired.load(Ordering::SeqCst), 1);
    let event = client.wait_for(|value| {
        value.get("t") == Some(&json!("event"))
            && value.get("channel") == Some(&json!("test:event"))
    });
    assert_eq!(event["args"], json!([{"n": 1}]));

    let written = client.ask(
        "store:write",
        json!(["chats/abc", {"id":"abc","messages":[{"role":"user","text":"hi"}]}]),
    );
    assert_eq!(written["ok"], true);
    let changed = client.wait_for(|value| value.get("channel") == Some(&json!("store:changed")));
    assert_eq!(changed["args"], json!(["chats/abc"]));
    let read = client.ask("store:read", json!(["chats/abc"]));
    assert_eq!(read["ok"], true);
    assert_eq!(read["value"]["messages"][0]["text"], "hi");
    let bad = client.ask("store:read", json!(["../secret"]));
    assert_eq!(bad["ok"], false);
    assert!(bad["message"].as_str().unwrap().contains("Bad store key"));
    let removed = client.ask("store:remove", json!(["chats/abc"]));
    assert_eq!(removed["ok"], true);
    let missing_value = client.ask("store:read", json!(["chats/abc"]));
    assert_eq!(missing_value["value"], Value::Null);

    let encoded = base64::engine::general_purpose::STANDARD.encode(b"hello upload");
    let upload = client.ask(
        "web:upload",
        json!(["../evil name.txt", {"$bytes": encoded}]),
    );
    assert_eq!(upload["ok"], true);
    let path = PathBuf::from(upload["value"].as_str().unwrap());
    assert!(path.starts_with(fixture.profile.join("web-uploads")));
    assert!(
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .ends_with("-evil name.txt")
    );
    assert_eq!(fs::read(&path).unwrap(), b"hello upload");
    let empty = client.ask("web:upload", json!(["x.txt", {"$bytes": ""}]));
    assert_eq!(empty["value"], "");
    let bad_bytes = client.ask("web:upload", json!(["x.txt", {"$bytes": "!!!"}]));
    assert_eq!(bad_bytes["value"], "");

    let status = client.ask("web:status", json!([]));
    assert_eq!(status["ok"], true);
    assert_eq!(status["value"]["running"], true);
    assert_eq!(status["value"]["port"], port);
    let enabled = client.ask("web:set", json!([{"enabled": true}]));
    assert_eq!(enabled["ok"], true);
    assert_eq!(enabled["value"]["running"], true);

    // Ping arrives on the short test heartbeat.
    let mut pinged = false;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !pinged {
        client.drain(Duration::from_millis(80));
        pinged = client
            .events
            .lock()
            .unwrap()
            .iter()
            .any(|event| event == &json!({"ping": true}));
    }
    assert!(pinged, "server heartbeat did not send a ping");

    server.set_enabled(false).unwrap();
    let closed = TcpStream::connect(&address);
    assert!(closed.is_err() || closed.unwrap().peer_addr().is_err());
}

#[test]
fn enabled_choice_persists_and_restores_on_the_saved_port() {
    let fixture = Fixture::new("persist");
    let listener = TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let first = fixture.server(port);
    assert_eq!(first.status()["enabled"], false);
    assert_eq!(first.status()["running"], false);
    assert_eq!(first.start_if_enabled().unwrap()["running"], false);
    let status = first.set_enabled(true).unwrap();
    assert_eq!(status["enabled"], true);
    assert_eq!(status["running"], true);
    assert_eq!(status["port"], port);
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(fixture.profile.join("web-access.json")).unwrap())
            .unwrap();
    assert_eq!(saved, json!({"enabled": true, "port": port}));
    let (code, _, _) = http(&format!("127.0.0.1:{port}"), "GET", "/");
    assert_eq!(code, 200);

    // Drop stops the listener and releases its port.
    drop(first);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());

    // A fresh process (same profile) restores the saved choice and port.
    let second = fixture.server(port);
    assert_eq!(second.status()["enabled"], true);
    assert_eq!(second.status()["running"], false);
    let restored = second.start_if_enabled().unwrap();
    assert_eq!(restored["running"], true);
    assert_eq!(restored["port"], port);
    assert!(restored["address"].is_string() || restored["address"].is_null());
    let (code, _, _) = http(&format!("127.0.0.1:{port}"), "GET", SHIM_PATH);
    assert_eq!(code, 200);

    // Off persists false and stops the listener.
    let off = second.set_enabled(false).unwrap();
    assert_eq!(off["enabled"], false);
    assert_eq!(off["running"], false);
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(fixture.profile.join("web-access.json")).unwrap())
            .unwrap();
    assert_eq!(saved, json!({"enabled": false, "port": port}));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    drop(second);

    // Corrupt state is not a crash and does not enable the server.
    fs::write(fixture.profile.join("web-access.json"), "not json").unwrap();
    let third = fixture.server(port);
    assert_eq!(third.status()["enabled"], false);
    assert_eq!(third.start_if_enabled().unwrap()["running"], false);
}

#[test]
fn failed_start_keeps_the_switch_off() {
    let fixture = Fixture::new("failure");
    fs::remove_file(fixture.root.join("index.html")).unwrap();
    let server = fixture.server(0);
    assert!(server.set_enabled(true).is_err());
    let status = server.status();
    assert_eq!(status["enabled"], false);
    assert_eq!(status["running"], false);
    let saved: Value =
        serde_json::from_str(&fs::read_to_string(fixture.profile.join("web-access.json")).unwrap())
            .unwrap();
    assert_eq!(saved["enabled"], false);
}
