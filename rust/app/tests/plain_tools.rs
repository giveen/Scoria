//! Loopback-backed tests for Source plain Chat limited tools.
use chrono::{Datelike, Duration as ChronoDuration, Local};
use scoria::{
    agent::{
        self, AgentContext, AgentEvent, PlainContext, PlainNoteEvent, RoutineContext, plain_tools,
    },
    calendar::Calendar,
    crypto::SecretKey,
    providers::ProviderConfig,
    routines::RoutineService,
    store::Store,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

const CODES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "scoria-plain-tools-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(path.join("workspace")).unwrap();
        fs::create_dir_all(path.join("profile/store")).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store::new(self.0.join("profile/store"))
    }
    fn scope(
        &self,
        mode: scoria::permissions::Mode,
        routines: Option<RoutineContext>,
    ) -> AgentContext {
        AgentContext {
            plans: None,
            questions: None,
            quiet: false,
            rules: None,
            compaction: None,
            project: false,
            cwd: self.0.join("workspace"),
            private_root: self.0.join("profile"),
            permission_mode: scoria::permissions::ModeHandle::new(mode),
            permission_grants: None,
            mcp: BTreeMap::new(),
            skills: None,
            routines,
            helpers: None,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn provider_server(replies: Vec<Value>) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            let split;
            loop {
                let n = socket.read(&mut buffer).unwrap();
                assert_ne!(n, 0);
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(at) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..at]);
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|s| s.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= at + 4 + length {
                        split = (at + 4, length);
                        break;
                    }
                }
            }
            requests.push(serde_json::from_slice(&bytes[split.0..split.0 + split.1]).unwrap());
            let body = reply.to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        }
        requests
    });
    (address, thread)
}

fn config(address: &str) -> ProviderConfig {
    ProviderConfig {
        id: "custom".into(),
        model: "fixture".into(),
        base_url: address.into(),
        ..Default::default()
    }
}

fn call_raw(name: &str, arguments: &str) -> Value {
    json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": format!("call-{name}"),
                    "type": "function",
                    "function": {"name": name, "arguments": arguments}
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": {"total_tokens": 4}
    })
}

fn call(name: &str, args: Value) -> Value {
    call_raw(name, &args.to_string())
}

fn done() -> Value {
    json!({
        "choices": [{"message": {"role": "assistant", "content": "Finished"}, "finish_reason": "stop"}],
        "usage": {"total_tokens": 2}
    })
}

fn tool_results(requests: &[Value]) -> Vec<String> {
    requests.last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["role"] == "tool")
        .map(|message| message["content"].as_str().unwrap_or("").to_owned())
        .collect()
}

// ---- Loopback web fixture -------------------------------------------------

const DDG_HTML: &str = r#"<!doctype html><html><body>
<div class="result result--ad"><a class="result__a" href="https://ads.example/">Ad</a></div>
<div class="result"><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2Fcoffee&amp;rut=1">Coffee Guide</a>
<div class="result__snippet">Best coffee beans</div></div>
</body></html>"#;

const BING_HTML: &str = r#"<html><body><ol>
<li class="b_algo"><h2><a href="https://www.bing.com/ck/a?u=a1aHR0cHM6Ly9leGFtcGxlLm9yZy9iaW5n">Bing Result</a></h2>
<div class="b_caption"><p>Bing snippet</p></div></li>
</ol></body></html>"#;

const PAGE_HTML: &str = r#"<!doctype html><html><head><title>Fixture Page</title><script>secret()</script></head>
<body><nav>Menu</nav><article><h1>Heading</h1><p>Hello world and <a href="/next">Next page</a>.</p>
<ul><li>One</li><li>Two</li></ul><pre>line1
line2</pre><img alt="Pic"></article><footer>Footer</footer></body></html>"#;

struct WebFixture {
    base: String,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl WebFixture {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let running = stop.clone();
        let thread = thread::spawn(move || {
            while !running.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = respond_web(stream);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base,
            stop,
            thread: Some(thread),
        }
    }
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }
}

impl Drop for WebFixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn respond_web(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut buffer = [0u8; 8192];
    let read = stream.read(&mut buffer)?;
    let head = String::from_utf8_lossy(&buffer[..read]);
    let target = head
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .unwrap_or("/");
    let path = target.split('?').next().unwrap_or("/");
    let (status, content_type, body, extra): (u16, &str, Vec<u8>, &str) = match path {
        "/ddg" => (
            200,
            "text/html; charset=utf-8",
            DDG_HTML.as_bytes().to_vec(),
            "",
        ),
        "/empty" => (
            200,
            "text/html; charset=utf-8",
            b"<html><body>No results</body></html>".to_vec(),
            "",
        ),
        "/bing" => (
            200,
            "text/html; charset=utf-8",
            BING_HTML.as_bytes().to_vec(),
            "",
        ),
        "/page" | "/next" => (
            200,
            "text/html; charset=utf-8",
            PAGE_HTML.as_bytes().to_vec(),
            "",
        ),
        "/json" => (200, "application/json", br#"{"b":2,"a":"x"}"#.to_vec(), ""),
        "/binary" => (200, "application/octet-stream", vec![0, 1, 2, 3], ""),
        "/missing" => (404, "text/plain", b"not here".to_vec(), ""),
        "/redirect" => (302, "text/plain", Vec::new(), "Location: /page\r\n"),
        "/long" => (200, "text/plain; charset=utf-8", vec![b'a'; 40_010], ""),
        _ => (404, "text/plain", b"unknown fixture".to_vec(), ""),
    };
    let reason = match status {
        200 => "OK",
        302 => "Found",
        404 => "Not Found",
        _ => "Error",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)?;
    stream.flush()
}

fn web_plain(web: &WebFixture, chat: &str) -> PlainContext {
    let mut plain = PlainContext::new(chat);
    plain.web.search_endpoints = [web.url("/ddg"), web.url("/bing")];
    plain
}

// ---- Source schema oracle --------------------------------------------------

fn original_plain_schemas() -> Vec<Value> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let script = r#"
const fs = require('fs'), vm = require('vm'), path = require('path');
const root = process.argv[1];
const source = fs.readFileSync(path.join(root, 'src/agent/agent-tool-schemas.js'), 'utf8');
const ctx = { window: { openghost: { platform: 'linux' } } };
vm.createContext(ctx);
vm.runInContext(source + '\nthis.__schemas = window.AgentToolSchemas({SHELL:{tool:"run_bash"}}).SCHEMAS;', ctx);
const wanted = ['web_search', 'fetch_url', 'memory', 'notepad', 'routine', 'calendar'];
process.stdout.write(JSON.stringify(wanted.map(name => ctx.__schemas.find(tool => tool.function.name === name))));
"#;
    let output = Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&root)
        .output()
        .expect("run original schema oracle with node");
    assert!(
        output.status.success(),
        "node schema oracle failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn schema_names(schemas: &[Value]) -> Vec<String> {
    schemas
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn plain_schemas_match_source_and_filter_exactly_like_chat_tools_for() {
    let fixture = Fixture::new("schemas");
    let service = Arc::new(RoutineService::new(fixture.store()).unwrap());
    let routines = RoutineContext {
        service,
        chat: "plain-chat".into(),
        effort: "high".into(),
    };
    let scope = fixture.scope(scoria::permissions::Mode::Full, Some(routines));
    let plain = PlainContext::new("plain-chat");

    let got = plain_tools::schemas(&scope, &plain);
    assert_eq!(got, original_plain_schemas());
    assert_eq!(
        schema_names(&got),
        [
            "web_search",
            "fetch_url",
            "memory",
            "notepad",
            "routine",
            "calendar"
        ]
    );

    let mut off = plain.clone();
    off.tools = false;
    assert!(plain_tools::schemas(&scope, &off).is_empty());

    let mut no_memory = plain.clone();
    no_memory.memory_on = false;
    assert_eq!(
        schema_names(&plain_tools::schemas(&scope, &no_memory)),
        ["web_search", "fetch_url", "notepad", "routine", "calendar"]
    );
    let mut off_chat = plain.clone();
    off_chat.memory_off = true;
    assert!(schema_names(&plain_tools::schemas(&scope, &off_chat)).contains(&"memory".into()));

    let mut no_notepad = plain.clone();
    no_notepad.notepad = false;
    assert_eq!(
        schema_names(&plain_tools::schemas(&scope, &no_notepad)),
        ["web_search", "fetch_url", "memory", "routine", "calendar"]
    );
    let mut no_calendar = plain.clone();
    no_calendar.calendar = false;
    assert_eq!(
        schema_names(&plain_tools::schemas(&scope, &no_calendar)),
        ["web_search", "fetch_url", "memory", "notepad", "routine"]
    );

    let scope_without_routines = fixture.scope(scoria::permissions::Mode::Full, None);
    assert_eq!(
        schema_names(&plain_tools::schemas(&scope_without_routines, &plain)),
        ["web_search", "fetch_url", "memory", "notepad", "calendar"]
    );

    // Source chatToolsFor does not hide the routine schema based on protection;
    // the call itself returns the Source password error.
    let mut protected = plain.clone();
    protected.protected = true;
    assert!(schema_names(&plain_tools::schemas(&scope, &protected)).contains(&"routine".into()));
}

// ---- Web loopback test -----------------------------------------------------

#[test]
fn web_search_and_fetch_url_use_loopback_pages_with_source_errors() {
    let fixture = Fixture::new("web");
    let web = WebFixture::new();
    let page = web.url("/page");
    let redirect = web.url("/redirect");
    let json_url = web.url("/json");
    let binary = web.url("/binary");
    let missing = web.url("/missing");
    let long = web.url("/long");
    let plain = web_plain(&web, "plain-chat");
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let (address, peer) = provider_server(vec![
        call("web_search", json!({"query": "coffee"})),
        call("fetch_url", json!({"url": page})),
        call("fetch_url", json!({"url": json_url})),
        call("fetch_url", json!({"url": binary})),
        call("fetch_url", json!({"url": missing})),
        call("fetch_url", json!({"url": long})),
        call("fetch_url", json!({"url": redirect})),
        call_raw("fetch_url", "{\"url\":"),
        call("read_file", json!({"path": "x"})),
        call("web_search", json!({"query": "   "})),
        call("fetch_url", json!({"url": "file:///etc/passwd"})),
        call(
            "fetch_url",
            json!({"url": "http://169.254.169.254/latest/meta-data"}),
        ),
        done(),
    ]);
    let mut approvals = Vec::new();
    let result = agent::run_plain(
        &config(&address),
        &[json!({"role": "user", "content": "Check the web"})],
        "Plain Chat fixture",
        &scope,
        &plain,
        |event| {
            if let AgentEvent::Approval { name, reply, .. } = event {
                approvals.push(name);
                reply.send(false).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(result["content"], "Finished");
    let requests = peer.join().unwrap();
    let tools = requests[0]["tools"].as_array().unwrap();
    assert_eq!(
        schema_names(tools),
        ["web_search", "fetch_url", "memory", "notepad", "calendar"]
    );
    assert!(!tools.iter().any(|tool| {
        matches!(
            tool["function"]["name"].as_str(),
            Some("read_file" | "run_bash" | "ask_user" | "plan")
        )
    }));
    assert!(
        approvals.is_empty(),
        "plain web/notepad/routines need no approval"
    );

    let tools = tool_results(&requests);
    assert_eq!(tools.len(), 12, "{tools:#?}");
    assert_eq!(
        tools[0],
        "1. Coffee Guide\nhttps://example.org/coffee\nBest coffee beans"
    );
    assert!(tools[1].starts_with(&format!("{page}\n\n")), "{}", tools[1]);
    for expected in [
        "# Fixture Page",
        "# Heading",
        &format!("Hello world and [Next page]({}/next).", web.base),
        "- One",
        "- Two",
        "```\nline1\nline2\n```",
        "[image: Pic]",
    ] {
        assert!(
            tools[1].contains(expected),
            "missing {expected}: {}",
            tools[1]
        );
    }
    assert!(!tools[1].contains("secret()"), "{}", tools[1]);
    assert!(!tools[1].contains("Menu"), "{}", tools[1]);
    assert!(!tools[1].contains("Footer"), "{}", tools[1]);
    assert!(
        tools[2].starts_with(&format!("{json_url}\n\n{{\n \"b\": 2,\n \"a\": \"x\"\n}}")),
        "{}",
        tools[2]
    );
    assert!(
        tools[3].starts_with(&format!("{binary}\nThis is application/octet-stream (")),
        "{}",
        tools[3]
    );
    assert!(
        tools[3].ends_with("it can't be read as text."),
        "{}",
        tools[3]
    );
    assert_eq!(tools[4], format!("{missing} (HTTP 404)\n\nnot here"));
    assert!(
        tools[5].contains("Characters 0–40000 of 40010"),
        "{}",
        &tools[5][..200.min(tools[5].len())]
    );
    assert!(
        tools[5].contains("Call fetch_url with start=40000 to read further."),
        "{}",
        &tools[5][tools[5].len() - 120..]
    );
    assert!(
        tools[6].starts_with(&format!("{page}\n\n# Fixture Page")),
        "{}",
        tools[6]
    );
    assert!(
        tools[7].starts_with("Error: the arguments are not valid JSON: {\"url\":"),
        "{}",
        tools[7]
    );
    assert!(tools[7].ends_with("Call the tool again with valid JSON."));
    assert_eq!(tools[8], "Error: that tool is not available in Chat mode.");
    assert_eq!(tools[9], "Error: query is empty");
    assert_eq!(
        tools[10],
        "Error: Only http and https addresses can be opened"
    );
    assert_eq!(
        tools[11],
        "Error: That address is a cloud metadata endpoint and is never fetched"
    );
}

#[test]
fn web_search_falls_back_to_bing_and_unwraps_redirect_links() {
    let fixture = Fixture::new("bing");
    let web = WebFixture::new();
    let mut plain = PlainContext::new("plain-chat");
    plain.web.search_endpoints = [web.url("/empty"), web.url("/bing")];
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let (address, peer) = provider_server(vec![
        call("web_search", json!({"query": "fallback"})),
        done(),
    ]);
    agent::run_plain(
        &config(&address),
        &[json!({"role": "user", "content": "Search"})],
        "Plain Chat fixture",
        &scope,
        &plain,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = peer.join().unwrap();
    let tools = tool_results(&requests);
    assert_eq!(
        tools[0],
        "1. Bing Result\nhttps://example.org/bing\nBing snippet"
    );
}

// ---- Notepad loopback test -------------------------------------------------

#[test]
fn notepad_tools_persist_source_format_and_emit_events() {
    let fixture = Fixture::new("notepad");
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut plain = PlainContext::new("plain-chat");
    plain.note_events = Some(events.clone());
    let (address, peer) = provider_server(vec![
        call(
            "notepad",
            json!({"action": "add", "text": "# Title\n- [ ] Call Mom\n==green:pay== **now**"}),
        ),
        call("notepad", json!({"action": "add", "text": "Buy milk"})),
        call("notepad", json!({"action": "remind", "id": "[n2]"})),
        call("notepad", json!({"action": "done", "id": "n2"})),
        call(
            "notepad",
            json!({"action": "edit", "id": "n1", "text": "## Plan\n1. First\n2. Second"}),
        ),
        call("notepad", json!({"action": "remind", "id": "n9"})),
        call("notepad", json!({"action": "add", "text": "   "})),
        call("notepad", json!({"action": "bogus"})),
        call("notepad", json!({"action": "remind", "id": "n2"})),
        done(),
    ]);
    agent::run_plain(
        &config(&address),
        &[json!({"role": "user", "content": "Use notes"})],
        "Plain Chat fixture",
        &scope,
        &plain,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = peer.join().unwrap();
    let results = tool_results(&requests);
    assert_eq!(
        results[0],
        "Written down as n1: \"Title\n[ ] Call Mom\npay now\". The user sees it in the chat and in their notepad, so there is no need to repeat it."
    );
    assert_eq!(
        results[1],
        "Written down as n2: \"Buy milk\". The user sees it in the chat and in their notepad, so there is no need to repeat it."
    );
    assert_eq!(
        results[2],
        "The user now sees the note in the chat: \"Buy milk\". Ask them in one short sentence whether to do it now, and do nothing about it until they say yes."
    );
    assert_eq!(results[3], "Ticked off: \"Buy milk\".");
    assert_eq!(
        results[4],
        "n1 now reads: \"## Plan\n1. First\n2. Second\". The user sees it in the chat and in their notepad, so there is no need to repeat it."
    );
    assert_eq!(
        results[5],
        "Error: there is no note n9. The notepad as it stands now:\n- [n1] ## Plan / 1. First / 2. Second"
    );
    assert_eq!(results[6], "Error: text is empty.");
    assert_eq!(
        results[7],
        "Error: action must be remind, done, add or edit."
    );
    assert_eq!(results[8], "Error: that note is ticked off already.");

    let stored: Value = serde_json::from_value(
        fixture
            .store()
            .read("notes/plain-chat")
            .unwrap()
            .expect("notes record"),
    )
    .unwrap();
    assert_eq!(stored["version"], 1);
    assert_eq!(stored["next"], 3);
    let items = stored["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let first = &items[0];
    assert_eq!(first["id"], "n1");
    assert_eq!(first["text"], "Plan\n- First\n- Second");
    assert_eq!(first["done"], false);
    assert_eq!(first["by"], "agent");
    assert_eq!(first["reminded"], 0);
    assert!(first["edited"].as_i64().is_some());
    assert!(first["html"].as_str().unwrap().contains("<ol>"));
    let second = &items[1];
    assert_eq!(second["id"], "n2");
    assert_eq!(second["text"], "Buy milk");
    assert_eq!(second["done"], true);
    assert!(second["reminded"].as_i64().unwrap() > 0);

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 5);
    assert!(matches!(&events[0], PlainNoteEvent::Added(note) if note["id"] == "n1"));
    if let PlainNoteEvent::Added(note) = &events[0] {
        assert!(
            note["html"]
                .as_str()
                .unwrap()
                .contains("data-tone=\"green\"")
        );
        assert!(note["html"].as_str().unwrap().contains("<b>now</b>"));
    }
    assert!(matches!(&events[1], PlainNoteEvent::Added(note) if note["id"] == "n2"));
    assert!(matches!(&events[2], PlainNoteEvent::Reminded(note) if note["id"] == "n2"));
    assert!(matches!(&events[3], PlainNoteEvent::Ticked(note) if note["id"] == "n2"));
    assert!(matches!(&events[4], PlainNoteEvent::Edited(note) if note["id"] == "n1"));
}

#[test]
fn protected_notepad_reseals_with_chat_key_and_never_leaks_plaintext() {
    let fixture = Fixture::new("sealed");
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let key = SecretKey::random();
    let mut plain = PlainContext::new("plain-chat");
    plain.protected = true;
    plain.chat_key = Some(key.clone());
    let mut approve = |_: &Value| Ok(false);
    let result = plain_tools::execute(
        &scope,
        &plain,
        "notepad",
        &json!({"action": "add", "text": "Secret note"}),
        &AtomicBool::new(false),
        &mut approve,
    )
    .unwrap();
    assert!(result.starts_with("Written down as n1: \"Secret note\"."));
    let stored = fixture
        .store()
        .read("notes/plain-chat")
        .unwrap()
        .expect("sealed notes store");
    assert_eq!(stored["version"], 1);
    assert!(stored.get("sealed").is_some(), "{stored}");
    assert!(!stored.to_string().contains("Secret note"));
    let sealed: scoria::crypto::Sealed = serde_json::from_value(stored["sealed"].clone()).unwrap();
    let opened = key.open(&sealed).unwrap();
    assert_eq!(opened["items"][0]["text"], "Secret note");

    let mut locked = PlainContext::new("plain-chat");
    locked.protected = true;
    let failed = plain_tools::execute(
        &scope,
        &locked,
        "notepad",
        &json!({"action": "add", "text": "Should not write"}),
        &AtomicBool::new(false),
        &mut approve,
    )
    .unwrap();
    assert!(failed.starts_with("Error: "), "{failed}");
    let unchanged = fixture.store().read("notes/plain-chat").unwrap().unwrap();
    assert_eq!(unchanged, stored);
}

// ---- Routine / calendar / memory loopback test -----------------------------

fn local_day(offset: i64) -> (String, &'static str) {
    let day = Local::now().date_naive() + ChronoDuration::days(offset);
    (
        day.format("%Y-%m-%d").to_string(),
        CODES[day.weekday().num_days_from_sunday() as usize],
    )
}

#[test]
fn routine_tool_adds_edits_pauses_and_resumes_with_source_messages() {
    let fixture = Fixture::new("routine");
    let service = Arc::new(RoutineService::new(fixture.store()).unwrap());
    let scope = fixture.scope(
        scoria::permissions::Mode::Full,
        Some(RoutineContext {
            service: service.clone(),
            chat: "plain-chat".into(),
            effort: "high".into(),
        }),
    );
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut plain = PlainContext::new("plain-chat");
    plain.note_events = Some(events.clone());
    let mut direct_approve = |_: &Value| Ok(false);
    let add = plain_tools::execute(
        &scope,
        &plain,
        "routine",
        &json!({"action": "add", "text": "Check prices", "when": {"kind": "daily", "time": "09:00"}}),
        &AtomicBool::new(false),
        &mut direct_approve,
    )
    .unwrap();
    assert!(add.starts_with("Set up as r"), "{add}");
    assert!(add.contains("every day at 9:00; it runs first"), "{add}");
    assert!(add.contains("The time on the computer now:"), "{add}");
    let item = service.list().unwrap().remove(0);
    assert_eq!(item.chat, "plain-chat");
    assert_eq!(item.effort, "high");
    assert!(!item.own);
    assert_eq!(item.by, "agent");
    assert_eq!(item.text, "Check prices");

    let edit = plain_tools::execute(
        &scope,
        &plain,
        "routine",
        &json!({"action": "edit", "id": format!("[{}]", item.id), "text": "Check prices again"}),
        &AtomicBool::new(false),
        &mut direct_approve,
    )
    .unwrap();
    assert!(
        edit.contains(&format!("{} now runs every day at 9:00; next ", item.id)),
        "{edit}"
    );
    assert!(edit.contains("Its task: \"Check prices again\"."), "{edit}");
    assert_eq!(service.list().unwrap()[0].text, "Check prices again");

    let pause = plain_tools::execute(
        &scope,
        &plain,
        "routine",
        &json!({"action": "pause", "id": item.id}),
        &AtomicBool::new(false),
        &mut direct_approve,
    )
    .unwrap();
    assert!(
        pause.starts_with(&format!(
            "{} is paused: it does not run until it is resumed. The time on the computer now:",
            item.id
        )),
        "{pause}"
    );
    assert!(service.list().unwrap()[0].paused);
    let resume = plain_tools::execute(
        &scope,
        &plain,
        "routine",
        &json!({"action": "resume", "id": item.id}),
        &AtomicBool::new(false),
        &mut direct_approve,
    )
    .unwrap();
    assert!(
        resume.starts_with(&format!("{} runs again; next ", item.id)),
        "{resume}"
    );
    assert!(!service.list().unwrap()[0].paused);

    let remove = plain_tools::execute(
        &scope,
        &plain,
        "routine",
        &json!({"action": "remove", "id": item.id}),
        &AtomicBool::new(false),
        &mut direct_approve,
    )
    .unwrap();
    assert_eq!(remove, format!("{} is removed.", item.id));
    assert!(service.list().unwrap().is_empty());
    let events = events.lock().unwrap();
    let kinds: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            PlainNoteEvent::Routine { kind, id, say, .. } if id == &item.id => {
                assert!(say.starts_with("Every day at 9:00"), "{say}");
                Some(*kind)
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["set", "changed", "paused", "resumed", "removed"]
    );
}

#[test]
fn calendar_and_memory_tools_for_plain_chat_persist_and_ask_for_user_calendar_edits() {
    let fixture = Fixture::new("calendar-memory");
    let store = fixture.store();
    let (user_date, user_weekday) = local_day(1);
    let (agent_date, agent_weekday) = local_day(2);
    let mut calendar = Calendar::load(&store).unwrap();
    let user_id = calendar
        .add(json!({
            "title": "Dentist",
            "kind": "task",
            "date": user_date,
            "weekday": user_weekday,
            "time": "12:00"
        }))
        .unwrap();
    calendar.save(&store).unwrap();

    // Full access is set on the scope on purpose: Source forces plain calendar
    // mode to ASK for edits of user-owned entries.
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut plain = PlainContext::new("plain-chat");
    plain.note_events = Some(events.clone());
    let (address, peer) = provider_server(vec![
        call(
            "calendar",
            json!({
                "action": "add",
                "title": "Meeting",
                "kind": "event",
                "date": agent_date,
                "weekday": agent_weekday,
                "time": "10:00",
                "duration": 30
            }),
        ),
        call(
            "calendar",
            json!({"action": "edit", "id": user_id, "title": "Renamed"}),
        ),
        call(
            "memory",
            json!({"action": "save", "text": "Likes  coffee\nand tea."}),
        ),
        call(
            "memory",
            json!({"action": "update", "id": "m1", "text": "Likes tea"}),
        ),
        call("memory", json!({"action": "forget", "id": "m1"})),
        done(),
    ]);
    let approvals = Arc::new(Mutex::new(Vec::new()));
    let seen = approvals.clone();
    agent::run_plain(
        &config(&address),
        &[json!({"role": "user", "content": "Calendar and memory"})],
        "Plain Chat fixture",
        &scope,
        &plain,
        |event| {
            if let AgentEvent::Approval {
                name,
                arguments,
                reply,
                ..
            } = event
            {
                seen.lock().unwrap().push((name, arguments));
                reply.send(false).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = peer.join().unwrap();
    let results = tool_results(&requests);
    let calendar_events: Vec<PlainNoteEvent> = events
        .lock()
        .unwrap()
        .iter()
        .filter(|event| matches!(event, PlainNoteEvent::Calendar { .. }))
        .cloned()
        .collect();
    assert_eq!(calendar_events.len(), 1, "{calendar_events:?}");
    use chrono::Datelike;
    let agent_day = chrono::NaiveDate::parse_from_str(&agent_date, "%Y-%m-%d").unwrap();
    let expected_when = format!(
        "{}, {} · 10:00",
        scoria::sidebar_model::weekday("en", agent_day.weekday().num_days_from_sunday()),
        scoria::sidebar_model::month_day("en", agent_day.month(), agent_day.day())
    );
    match &calendar_events[0] {
        PlainNoteEvent::Calendar {
            kind,
            item,
            key,
            title,
            when,
            remind,
        } => {
            assert_eq!(kind, &"added");
            assert!(!item.is_empty());
            assert_eq!(title, "Meeting");
            assert_eq!(key, "");
            assert_eq!(when, &expected_when);
            assert_eq!(remind, &None);
        }
        _ => unreachable!(),
    }
    assert_eq!(results.len(), 5);
    assert!(results[0].starts_with("Added "), "{}", results[0]);
    assert!(results[0].contains("Meeting"), "{}", results[0]);
    assert_eq!(
        results[1],
        "The user declined this change: the entry stays as it was. Do not try again unless they ask."
    );
    assert_eq!(
        results[2],
        "Remembered as m1: \"Likes coffee and tea.\". The app tells the user in the chat that the memory was updated, so there is no need to say it."
    );
    assert_eq!(results[3], "Record m1 now says: \"Likes tea\".");
    assert_eq!(results[4], "Forgotten: \"Likes tea\".");

    let approvals = approvals.lock().unwrap();
    assert_eq!(approvals.len(), 1);
    assert_eq!(approvals[0].0, "calendar");
    assert_eq!(approvals[0].1["action"], "edit");

    let calendar = Calendar::load(&store).unwrap();
    assert_eq!(calendar.items.len(), 2);
    let user = calendar
        .items
        .iter()
        .find(|item| item.id == user_id)
        .unwrap();
    assert_eq!(
        user.title, "Dentist",
        "declined edit must not change the entry"
    );
    let agent_item = calendar
        .items
        .iter()
        .find(|item| item.title == "Meeting")
        .unwrap();
    assert_eq!(agent_item.by, "agent");
    assert_eq!(agent_item.chat.as_deref(), Some("plain-chat"));

    let memory = store.read("memory").unwrap().unwrap();
    assert_eq!(memory["version"], 1);
    assert_eq!(memory["on"], true);
    assert_eq!(memory["next"], 2);
    assert_eq!(memory["items"], json!([]));
    let events = events.lock().unwrap();
    assert_eq!(events.len(), 4);
    assert!(matches!(
        &events[0],
        PlainNoteEvent::Calendar { kind: "added", .. }
    ));
    assert!(matches!(
        &events[1],
        PlainNoteEvent::Memory { kind: "save", text } if text == "Likes coffee and tea."
    ));
    assert!(matches!(
        &events[2],
        PlainNoteEvent::Memory { kind: "update", text } if text == "Likes tea"
    ));
    assert!(matches!(
        &events[3],
        PlainNoteEvent::Memory { kind: "forget", text } if text == "Likes tea"
    ));
}

#[test]
fn plain_calendar_pills_cover_edit_move_done_undone_and_remove() {
    let fixture = Fixture::new("calendar-pill-actions");
    let store = fixture.store();
    let (date, weekday) = local_day(2);
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut plain = PlainContext::new("plain-chat");
    plain.note_events = Some(events.clone());
    let mut approve = |_: &Value| Ok(true);
    let cancel = AtomicBool::new(false);
    let mut call = |args: Value| {
        plain_tools::execute(&scope, &plain, "calendar", &args, &cancel, &mut approve).unwrap()
    };
    let added = call(json!({
        "action": "add",
        "title": "Standup",
        "kind": "task",
        "date": date,
        "weekday": weekday,
        "time": "09:00",
        "repeat": {"freq": "daily"}
    }));
    assert!(added.starts_with("Added "), "{added}");
    let id = Calendar::load(&store)
        .unwrap()
        .items
        .iter()
        .find(|item| item.title == "Standup")
        .unwrap()
        .id
        .clone();
    let changed = call(json!({"action": "edit", "id": id, "title": "Standup renamed"}));
    assert!(changed.starts_with("Changed: "), "{changed}");
    let done = call(json!({"action": "done", "id": id, "occurrence": date}));
    assert!(done.starts_with("Ticked off"), "{done}");
    let undone = call(json!({"action": "done", "undone": true, "id": id, "occurrence": date}));
    assert!(undone.starts_with("Ticked back"), "{undone}");
    let moved = call(json!({"action": "move", "id": id, "occurrence": date, "time": "11:00"}));
    assert!(moved.starts_with("Moved: "), "{moved}");
    let removed = call(json!({"action": "remove", "id": id, "occurrence": date}));
    assert!(removed.starts_with("Removed: "), "{removed}");
    let day = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").unwrap();
    use chrono::Datelike;
    let near = format!(
        "{}, {}",
        scoria::sidebar_model::weekday("en", day.weekday().num_days_from_sunday()),
        scoria::sidebar_model::month_day("en", day.month(), day.day())
    );
    let events = events.lock().unwrap();
    let calendar_events: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            PlainNoteEvent::Calendar {
                kind,
                item,
                key,
                title,
                when,
                remind,
            } => Some((*kind, item, key, title, when, *remind)),
            _ => None,
        })
        .collect();
    let kinds: Vec<_> = calendar_events.iter().map(|event| event.0).collect();
    assert_eq!(
        kinds,
        vec!["added", "changed", "done", "undone", "moved", "removed"]
    );
    assert!(calendar_events.iter().all(|event| event.1 == &id));
    assert_eq!(calendar_events[0].3, "Standup");
    assert!(
        calendar_events[1..]
            .iter()
            .all(|event| event.3 == "Standup renamed")
    );
    assert!(calendar_events.iter().all(|event| event.5.is_none()));
    assert_eq!(calendar_events[0].2.as_str(), "");
    assert_eq!(calendar_events[0].4.as_str(), format!("{near} · 9:00"));
    assert_eq!(calendar_events[1].2.as_str(), "");
    assert_eq!(calendar_events[1].4.as_str(), format!("{near} · 9:00"));
    let occurrence = format!("{date}T09:00");
    assert_eq!(calendar_events[2].2.as_str(), occurrence);
    assert_eq!(calendar_events[2].4.as_str(), format!("{near} · 9:00"));
    assert_eq!(calendar_events[3].2.as_str(), occurrence);
    assert_eq!(calendar_events[3].4.as_str(), format!("{near} · 9:00"));
    assert_eq!(
        calendar_events[4].2.as_str(),
        occurrence,
        "moved pill keeps the source key"
    );
    assert_eq!(calendar_events[4].4.as_str(), format!("{near} · 11:00"));
    assert!(calendar_events[5].2.starts_with(&date));
    assert!(!calendar_events[5].2.is_empty());
}

#[test]
fn plain_calendar_moved_pill_clears_removed_time_for_recurring_occurrence() {
    let fixture = Fixture::new("calendar-pill-clear-time");
    let store = fixture.store();
    let (date, weekday) = local_day(2);
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let events = Arc::new(Mutex::new(Vec::new()));
    let mut plain = PlainContext::new("plain-chat");
    plain.note_events = Some(events.clone());
    let mut approve = |_: &Value| Ok(true);
    let cancel = AtomicBool::new(false);
    let mut call = |args: Value| {
        plain_tools::execute(&scope, &plain, "calendar", &args, &cancel, &mut approve).unwrap()
    };
    let added = call(json!({
        "action": "add",
        "title": "Stretch",
        "kind": "task",
        "date": date,
        "weekday": weekday,
        "time": "09:00",
        "repeat": {"freq": "daily"}
    }));
    assert!(added.starts_with("Added "), "{added}");
    let id = Calendar::load(&store)
        .unwrap()
        .items
        .iter()
        .find(|item| item.title == "Stretch")
        .unwrap()
        .id
        .clone();
    let moved = call(json!({
        "action": "move",
        "id": id,
        "occurrence": date,
        "time": null
    }));
    assert!(moved.starts_with("Moved: "), "{moved}");
    let day = chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").unwrap();
    use chrono::Datelike;
    let near = format!(
        "{}, {}",
        scoria::sidebar_model::weekday("en", day.weekday().num_days_from_sunday()),
        scoria::sidebar_model::month_day("en", day.month(), day.day())
    );
    let events = events.lock().unwrap();
    let moved = events
        .iter()
        .find_map(|event| match event {
            PlainNoteEvent::Calendar {
                kind, key, when, ..
            } if *kind == "moved" => Some((key, when)),
            _ => None,
        })
        .expect("moved pill event");
    assert_eq!(moved.0.as_str(), format!("{date}T09:00"));
    assert_eq!(
        moved.1.as_str(),
        near,
        "cleared time must not fall back to 09:00"
    );
}

#[test]
fn pill_text_matches_source_pad_pill_stripping() {
    assert_eq!(
        plain_tools::pill_text("Title\n[ ] Call Mom\npay now"),
        "Title · Call Mom · pay now"
    );
    assert_eq!(
        plain_tools::pill_text(" - dash\n [x] done\n\n  plain  "),
        "dash · done · plain"
    );
    assert_eq!(plain_tools::pill_text("   \n\t"), "");
}

#[test]
fn plain_tool_error_branches_match_source_messages() {
    let fixture = Fixture::new("errors");
    let store = fixture.store();
    let service = Arc::new(RoutineService::new(store.clone()).unwrap());
    let routines = RoutineContext {
        service: service.clone(),
        chat: "plain-chat".into(),
        effort: "high".into(),
    };
    let scope = fixture.scope(scoria::permissions::Mode::Full, Some(routines));
    let plain = PlainContext::new("plain-chat");
    let run = |scope: &AgentContext, plain: &PlainContext, name: &str, args: Value| {
        let mut approve = |_: &Value| Ok(false);
        plain_tools::execute(
            scope,
            plain,
            name,
            &args,
            &AtomicBool::new(false),
            &mut approve,
        )
        .unwrap()
    };

    let mut protected = plain.clone();
    protected.protected = true;
    assert_eq!(
        run(
            &scope,
            &protected,
            "routine",
            json!({"action": "add", "text": "x", "when": {"kind": "daily", "time": "09:00"}})
        ),
        "Error: this chat is protected by a password, and a routine cannot run in it while it is locked. Tell the user to set the routine up in a chat without a password."
    );
    let no_routines_scope = fixture.scope(scoria::permissions::Mode::Full, None);
    assert_eq!(
        run(
            &no_routines_scope,
            &plain,
            "routine",
            json!({"action": "add"})
        ),
        "Error: routines belong to the main conversation. From the mini chat they can only be read."
    );
    assert_eq!(
        run(
            &scope,
            &plain,
            "routine",
            json!({"action": "add", "when": {"kind": "daily", "time": "09:00"}})
        ),
        "Error: text is empty: say what to do each time."
    );
    let past = run(
        &scope,
        &plain,
        "routine",
        json!({"action": "add", "text": "Old", "when": {"kind": "once", "at": "2000-01-01T00:00:00"}}),
    );
    assert!(
        past.starts_with(
            "Error: that moment has passed. Give a time ahead. The time on the computer now:"
        ),
        "{past}"
    );
    assert_eq!(
        run(&scope, &plain, "routine", json!({"action": "bogus"})),
        "Error: action must be add, edit, pause, resume or remove."
    );
    assert_eq!(
        run(
            &scope,
            &plain,
            "routine",
            json!({"action": "remove", "id": "nope"})
        ),
        "Error: this chat has no routine nope. The routines of this chat:\n- This chat has no routines now."
    );

    let mut off_chat = plain.clone();
    off_chat.memory_off = true;
    assert_eq!(
        run(
            &scope,
            &off_chat,
            "memory",
            json!({"action": "save", "text": "x"})
        ),
        "Memory is off for this chat: nothing is read from it or saved to it here."
    );
    let mut off_global = plain.clone();
    off_global.memory_on = false;
    assert_eq!(
        run(
            &scope,
            &off_global,
            "memory",
            json!({"action": "save", "text": "x"})
        ),
        "Error: the user has switched the memory off, so nothing can be saved or changed. Go on without it."
    );
    let mut locked = plain.clone();
    locked.memory_locked = true;
    assert_eq!(
        run(
            &scope,
            &locked,
            "memory",
            json!({"action": "save", "text": "x"})
        ),
        "Error: this chat is protected by a password, and nothing said in it goes into the memory that every chat reads. Go on without saving."
    );
    assert_eq!(
        run(&scope, &plain, "memory", json!({"action": "bogus"})),
        "Error: action must be save, update or forget."
    );
    assert_eq!(
        run(
            &scope,
            &plain,
            "memory",
            json!({"action": "save", "text": "   "})
        ),
        "Error: text is empty."
    );
    assert!(
        run(
            &scope,
            &plain,
            "memory",
            json!({"action": "update", "id": "nope", "text": "x"})
        )
        .starts_with("Error: there is no record nope. The memory as it stands now:")
    );

    // 60 records makes the memory full; the Source response appends the current list.
    let items: Vec<Value> = (1..=60)
        .map(|n| json!({"id": format!("m{n}"), "text": format!("Record {n}"), "at": 1, "by": "user"}))
        .collect();
    store
        .write(
            "memory",
            &json!({"version":1,"on":true,"next":61,"items":items}),
        )
        .unwrap();
    let full = run(
        &scope,
        &plain,
        "memory",
        json!({"action": "save", "text": "New"}),
    );
    assert!(full.starts_with("Error: the memory is full."), "{full}");
    assert!(
        full.contains("The memory as it stands now:\n- [m1] Record 1"),
        "{full}"
    );

    assert_eq!(
        run(&scope, &plain, "notepad", json!({"action": "bogus"})),
        "Error: action must be remind, done, add or edit."
    );
    assert_eq!(
        run(&scope, &plain, "read_file", json!({"path": "x"})),
        "Error: that tool is not available in Chat mode."
    );
}

#[test]
fn plain_prompt_includes_source_formatting_and_global_memory_off_gates_notes_and_tool() {
    let fixture = Fixture::new("memory-gate");
    let scope = fixture.scope(scoria::permissions::Mode::Full, None);
    let run = |plain: &PlainContext, name: &str, args: Value| {
        let mut approve = |_: &Value| Ok(false);
        plain_tools::execute(
            &scope,
            plain,
            name,
            &args,
            &AtomicBool::new(false),
            &mut approve,
        )
        .unwrap()
    };
    let prompt = plain_tools::system_prompt(true, true, true, true, true);
    assert!(
        prompt.starts_with("You are Scoria, running inside the Scoria desktop app in Chat mode.")
    );
    assert!(prompt.contains("\n\n# Formatting\nFormat replies in Markdown"));
    assert!(prompt.contains("fenced block whose language is exactly mermaid"));

    let store = fixture.store();
    store
        .write(
            "memory",
            &json!({"version":1,"on":true,"next":2,"items":[{"id":"m1","text":"SENTINEL_MEMORY","at":1,"by":"user"}]}),
        )
        .unwrap();
    let plain = PlainContext::new("chat");
    let notes = plain_tools::context_notes(&scope, &plain, &[]);
    assert!(
        serde_json::to_string(&notes)
            .unwrap()
            .contains("SENTINEL_MEMORY")
    );

    let mut off = plain.clone();
    off.memory_on = false;
    let notes = plain_tools::context_notes(&scope, &off, &[]);
    assert!(
        !serde_json::to_string(&notes)
            .unwrap()
            .contains("SENTINEL_MEMORY")
    );
    let prior = vec![json!({
        "role": "user",
        "content": "This note comes from the app, not from the user: what you remember about the user from all their chats, as it stands now.\n- [m1] SENTINEL_MEMORY"
    })];
    let notes = plain_tools::context_notes(&scope, &off, &prior);
    let wire = serde_json::to_string(&notes).unwrap();
    assert!(
        !wire.contains("SENTINEL_MEMORY") && wire.contains("switched the memory off"),
        "{wire}"
    );
    assert_eq!(
        run(&off, "memory", json!({"action": "save", "text": "x"})),
        "Error: the user has switched the memory off, so nothing can be saved or changed. Go on without it."
    );

    store
        .write(
            "memory",
            &json!({"version":1,"on":false,"next":2,"items":[{"id":"m1","text":"SENTINEL_MEMORY","at":1,"by":"user"}]}),
        )
        .unwrap();
    assert_eq!(
        run(&plain, "memory", json!({"action": "save", "text": "x"})),
        "Error: the user has switched the memory off, so nothing can be saved or changed. Go on without it."
    );
}
