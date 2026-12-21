//! Native LAN web data channels through the real HTTP/WebSocket server.
use scoria::{
    skills::Skills,
    store::Store,
    web_channels,
    web_server::{Bridge, ShimState, WS_PATH, WebServer, register_store},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    sync::Arc,
    thread,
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
        let base = std::env::temp_dir().join(format!(
            "scoria-web-channels-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        let root = base.join("app");
        let profile = base.join("profile");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&profile).unwrap();
        fs::write(
            root.join("index.html"),
            "<html><script src=\"src/ui/script.js\"></script></html>",
        )
        .unwrap();
        fs::create_dir_all(root.join("src/ui")).unwrap();
        fs::write(root.join("src/ui/script.js"), "console.log(1)").unwrap();
        let store = Store::new(profile.join("store"));
        Self {
            base,
            root,
            profile,
            store,
        }
    }
    fn server(&self, bridge: Arc<Bridge>) -> (WebServer, String) {
        let shim = Arc::new(|| ShimState {
            keys: json!({}),
            plaintext: false,
        });
        let server =
            WebServer::new_with_port(self.root.clone(), self.profile.clone(), bridge, shim, 0);
        let status = server.set_enabled(true).unwrap();
        let port = status["port"].as_u64().unwrap();
        (server, format!("127.0.0.1:{port}"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn ws_connect(address: &str) -> WebSocket<TcpStream> {
    let stream = TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let request = Request::builder()
        .uri(format!("ws://{address}{WS_PATH}"))
        .header("Host", address)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .body(())
        .unwrap();
    tungstenite::client(request, stream)
        .map(|(socket, _)| socket)
        .unwrap_or_else(|error| panic!("websocket handshake: {error}"))
}

struct Client {
    socket: WebSocket<TcpStream>,
    inbox: Vec<Value>,
    next: u64,
}
impl Client {
    fn connect(address: &str) -> Self {
        Self {
            socket: ws_connect(address),
            inbox: Vec::new(),
            next: 1,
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
        let deadline = Instant::now() + Duration::from_secs(8);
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
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(index) = self.inbox.iter().position(&condition) {
                return self.inbox.remove(index);
            }
            assert!(Instant::now() < deadline, "expected event not received");
            self.drain(Duration::from_millis(50));
        }
    }
}

fn read(path: PathBuf) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn quick_notify_awake_routines_and_calendar_round_trip() {
    let fixture = Fixture::new("data");
    let bridge = Arc::new(Bridge::new());
    register_store(&bridge, fixture.store.clone());
    web_channels::register(&bridge, fixture.profile.clone(), fixture.store.clone());
    let (server, address) = fixture.server(bridge);
    let mut client = Client::connect(&address);

    // Notifications.
    let state = client.ask("notify:get", json!([]));
    assert_eq!(state["ok"], true);
    assert_eq!(state["value"], json!({"on": true, "sound": true}));
    let set = client.ask("notify:set", json!([{"on": false, "sound": false}]));
    assert_eq!(set["ok"], true);
    assert_eq!(set["value"], json!({"on": false, "sound": false}));
    assert_eq!(
        read(fixture.profile.join("notify.json")),
        json!({"on": false, "sound": false})
    );
    let invalid = client.ask("notify:set", json!([null]));
    assert_eq!(invalid["value"], Value::Null);

    // Quick chat settings (width/height/fx/fy stay as loaded, shortcut falls back when invalid).
    let quick = client.ask("quick:get", json!([]));
    assert_eq!(quick["ok"], true);
    assert_eq!(quick["value"]["on"], true);
    assert_eq!(quick["value"]["shortcut"], "Alt+Space");
    assert_eq!(quick["value"]["failed"], false);
    assert_eq!(quick["value"]["canStart"], false);
    assert!(quick["value"]["platform"].is_string());
    let quick_set = client.ask(
        "quick:set",
        json!([{"on": false, "startup": true, "shortcut": "Alt+Q"}]),
    );
    assert_eq!(quick_set["ok"], true);
    assert_eq!(quick_set["value"]["on"], false);
    assert_eq!(quick_set["value"]["startup"], true);
    assert_eq!(quick_set["value"]["shortcut"], "Alt+Q");
    let saved = read(fixture.profile.join("quick.json"));
    assert_eq!(saved["on"], false);
    assert_eq!(saved["startup"], true);
    assert_eq!(saved["shortcut"], "Alt+Q");
    assert_eq!(saved["width"], 380.0);
    let bad_shortcut = client.ask(
        "quick:set",
        json!([{"on": true, "shortcut": "not a shortcut"}]),
    );
    assert_eq!(bad_shortcut["value"]["shortcut"], "Alt+Q");
    assert_eq!(bad_shortcut["value"]["on"], true);

    // Awake state and persistence; held follows live routines.
    let awake = client.ask("awake:get", json!([]));
    assert_eq!(awake["ok"], true);
    assert_eq!(awake["value"]["on"], true);
    assert_eq!(awake["value"]["lid"], !cfg!(target_os = "macos"));
    assert_eq!(awake["value"]["held"], false);
    let awake_set = client.ask("awake:set", json!([{"on": false, "lid": false}]));
    assert_eq!(awake_set["ok"], true);
    assert_eq!(awake_set["value"]["on"], false);
    assert_eq!(awake_set["value"]["lid"], false);
    assert_eq!(
        read(fixture.profile.join("awake.json")),
        json!({"on": false, "lid": false})
    );

    // Routines CRUD and events.
    assert_eq!(client.ask("routines:list", json!([]))["value"], json!([]));
    let added = client.ask(
        "routines:add",
        json!([{
            "text": "Daily check",
            "chat": "chat-1",
            "rule": {"kind": "daily", "time": "10:00"},
        }]),
    );
    assert_eq!(added["ok"], true);
    let id = added["value"]["item"]["id"].as_str().unwrap().to_owned();
    assert_eq!(added["value"]["item"]["text"], "Daily check");
    assert_eq!(added["value"]["item"]["chat"], "chat-1");
    let changed = client.wait_for(|value| value.get("channel") == Some(&json!("routines:changed")));
    assert_eq!(changed["args"][0].as_array().unwrap().len(), 1);
    assert_eq!(changed["args"][0][0]["id"], id);
    let listed = client.ask("routines:list", json!([]));
    assert_eq!(listed["value"].as_array().unwrap().len(), 1);
    assert_eq!(listed["value"][0]["id"], id);
    // A live routine holds the awake state through the bridge.
    assert_eq!(client.ask("awake:get", json!([]))["value"]["held"], true);
    let updated = client.ask("routines:update", json!([id, {"text": "Changed task"}]));
    assert_eq!(updated["value"]["item"]["text"], "Changed task");
    let missing_text = client.ask(
        "routines:add",
        json!([{"chat": "chat-1", "rule": {"kind": "daily", "time": "10:00"}}]),
    );
    assert_eq!(missing_text["value"], json!({"error": "text"}));
    let past = client.ask(
        "routines:add",
        json!([{
            "text": "Old task",
            "chat": "chat-1",
            "rule": {"kind": "once", "at": "2000-01-01T00:00:00Z"},
        }]),
    );
    assert_eq!(past["value"], json!({"error": "past"}));
    let unavailable = client.ask("routines:now", json!([id]));
    assert_eq!(unavailable["value"]["error"], "unavailable");
    assert_eq!(
        client.ask("routines:now", json!(["missing"]))["value"],
        json!({"error": "none"})
    );
    let removed = client.ask("routines:remove", json!([id]));
    assert_eq!(removed["value"], json!({"ok": true}));
    assert_eq!(
        client.ask("routines:remove", json!([id]))["value"],
        json!({"ok": false})
    );
    assert_eq!(client.ask("awake:get", json!([]))["value"]["held"], false);
    assert_eq!(
        client.ask("routines:forget", json!(["chat-none"]))["value"],
        json!(true)
    );
    let update_missing = client.ask("routines:update", json!(["missing", {"text": "x"}]));
    assert_eq!(update_missing["value"], json!({"error": "none"}));

    // Calendar CRUD, tags, snooze and events.
    let initial = client.ask("calendar:get", json!([]));
    assert_eq!(initial["ok"], true);
    assert_eq!(initial["value"]["items"], json!([]));
    assert_eq!(initial["value"]["zone"], "local");
    let added = client.ask(
        "calendar:add",
        json!([{"title": "Meeting", "date": "2026-12-20", "time": "10:00"}]),
    );
    assert_eq!(added["ok"], true, "{added}");
    let calendar_id = added["value"]["item"]["id"].as_str().unwrap().to_owned();
    assert_eq!(added["value"]["item"]["title"], "Meeting");
    let event = client.wait_for(|value| value.get("channel") == Some(&json!("calendar:changed")));
    assert_eq!(event["args"][0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        client.ask("calendar:add", json!([{"date": "2026-12-20"}]))["value"],
        json!({"error": "title"})
    );
    let edited = client.ask(
        "calendar:update",
        json!([calendar_id, {"title": "Renamed", "time": "11:00"}]),
    );
    assert_eq!(edited["value"]["item"]["title"], "Renamed");
    assert_eq!(edited["value"]["item"]["time"], "11:00");
    assert_eq!(
        client.ask("calendar:update", json!(["missing", {"title": "x"}]))["value"],
        json!({"error": "none"})
    );
    let tags = client.ask(
        "calendar:tags",
        json!([[{"name": "Work", "tone": "green"}, {"name": "  "}, {"name": "Home", "tone": "purple"}]]),
    );
    assert_eq!(tags["value"]["tags"].as_array().unwrap().len(), 2);
    assert_eq!(tags["value"]["tags"][0]["name"], "Work");
    assert_eq!(tags["value"]["tags"][1]["tone"], "blue");
    assert_eq!(
        client.ask("calendar:tags", json!([null]))["value"],
        json!({"error": "tags"})
    );
    let snoozed = client.ask("calendar:snooze", json!([calendar_id, "key-1", 5]));
    assert_eq!(snoozed["value"], json!({"ok": true}));
    let stored = read(fixture.profile.join("store/calendar.json"));
    assert_eq!(stored["snoozed"][0]["id"], calendar_id);
    assert_eq!(stored["snoozed"][0]["key"], "key-1");
    assert_eq!(
        client.ask("calendar:snooze", json!(["missing", "key-1", 5]))["value"],
        json!({"error": "none"})
    );
    assert_eq!(
        client.ask("calendar:feed-update", json!(["missing", {}]))["value"],
        json!({"error": "none"})
    );
    assert_eq!(
        client.ask("calendar:feed", json!([{}]))["value"],
        json!({"error": "address"})
    );
    assert_eq!(
        client.ask("calendar:feed-refresh", json!(["x"]))["value"],
        json!({"error": "none"})
    );
    assert_eq!(
        client.ask("calendar:import", json!([]))["value"]["error"],
        "unavailable"
    );
    assert_eq!(
        client.ask("calendar:restore", json!([]))["value"],
        json!({"error": "none"})
    );
    let removed = client.ask("calendar:remove", json!([calendar_id]));
    assert_eq!(removed["value"], json!({"ok": true}));
    assert_eq!(
        client.ask("calendar:get", json!([]))["value"]["items"],
        json!([])
    );
    let mut restored = added["value"]["item"].clone();
    restored["title"] = json!("Restored meeting");
    let restore = client.ask("calendar:restore", json!([restored]));
    assert_eq!(restore["ok"], true, "{restore}");
    assert_eq!(restore["value"]["item"]["id"], calendar_id);
    assert_eq!(restore["value"]["item"]["title"], "Restored meeting");
    assert_eq!(
        read(fixture.profile.join("store/calendar.json"))["items"][0]["id"],
        calendar_id
    );
    assert_eq!(
        client.ask("calendar:restore", json!([{"id": "missing"}]))["value"],
        json!({"error": "title"})
    );
    let changed = client.wait_for(|value| {
        value.get("channel") == Some(&json!("calendar:changed"))
            && value["args"][0]["items"].as_array().is_some_and(|items| {
                items.len() == 1 && items[0]["title"] == json!("Restored meeting")
            })
    });
    assert_eq!(changed["args"][0]["items"][0]["title"], "Restored meeting");
    assert_eq!(
        client.ask("calendar:remove", json!([calendar_id]))["value"],
        json!({"ok": true})
    );
    assert_eq!(
        client.ask("calendar:get", json!([]))["value"]["items"],
        json!([])
    );

    server.set_enabled(false).unwrap();
}

fn skill_document(name: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: A skill served for the web bridge test\n---\n# {name}\n\nFollow these steps.\n"
    )
}

#[test]
fn skills_channels_list_read_prepare_commit_and_discard() {
    let fixture = Fixture::new("skills");
    let home = fixture.base.join("home");
    let chats = fixture.base.join("chats");
    let skill_dir = home.join(".agents/skills/demo");
    fs::create_dir_all(&skill_dir).unwrap();
    fs::write(skill_dir.join("SKILL.md"), skill_document("Demo")).unwrap();
    fs::write(skill_dir.join("note.txt"), "reference notes").unwrap();
    let skills = Skills::new(home.clone(), chats.clone(), vec![fixture.profile.clone()]);
    let bridge = Arc::new(Bridge::new());
    web_channels::register_skills(&bridge, skills);
    let (server, address) = fixture.server(bridge);
    let mut client = Client::connect(&address);

    let listed = client.ask("skills:list", json!([null]));
    assert_eq!(listed["ok"], true);
    let items = listed["value"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["name"], "Demo");
    assert_eq!(items[0]["from"], "agents");
    assert!(items[0].get("file").is_none());
    assert_eq!(
        client.ask("skills:list", json!(["not a real path"]))["value"],
        json!([{"compatibility":"","description":"A skill served for the web bridge test","dir": skill_dir.to_string_lossy(),"from":"agents","license":"","name":"Demo","scripts":false,"source":""}]),
    );

    let document = client.ask("skills:read", json!(["Demo", null]));
    assert_eq!(document["ok"], true);
    assert_eq!(document["value"]["name"], "Demo");
    assert!(
        document["value"]["body"]
            .as_str()
            .unwrap()
            .contains("Follow these steps.")
    );
    assert_eq!(document["value"]["files"], json!(["note.txt"]));
    assert_eq!(
        client.ask("skills:read", json!(["Missing", null]))["value"],
        Value::Null
    );

    // A loopback HTTP server serves the SKILL.md that prepare downloads.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = skill_document("Remote");
    let server_thread = thread::spawn(move || {
        for stream in listener.incoming().take(2) {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/markdown\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    let url = format!("http://127.0.0.1:{port}/remote/SKILL.md");
    let prepared = client.ask("skills:prepare", json!([url, ""]));
    assert_eq!(prepared["ok"], true, "{prepared}");
    let token = prepared["value"]["token"]
        .as_str()
        .unwrap_or_else(|| panic!("prepare did not stage: {prepared}"))
        .to_owned();
    assert_eq!(prepared["value"]["skill"]["name"], "Remote");

    let committed = client.ask("skills:commit", json!([token]));
    assert_eq!(committed["ok"], true, "{committed}");
    assert_eq!(committed["value"]["skill"]["name"], "Remote");
    assert_eq!(committed["value"]["updated"], false);
    assert!(committed["value"]["skill"]["files"].is_array());
    let installed = home.join(".agents/skills/remote/SKILL.md");
    assert!(installed.is_file());
    let changed = client.wait_for(|value| value.get("channel") == Some(&json!("skills:changed")));
    assert_eq!(changed["args"], json!([]));
    let again = client.ask("skills:commit", json!([token]));
    assert!(
        again["value"]["error"]
            .as_str()
            .unwrap()
            .contains("no longer waiting to be added")
    );

    let listed = client.ask("skills:list", json!([null]));
    let names: Vec<String> = listed["value"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, vec!["Demo".to_owned(), "Remote".to_owned()]);

    // Prepare the same link again and discard the staged update.
    let prepared = client.ask("skills:prepare", json!([url, ""]));
    let token = prepared["value"]["token"]
        .as_str()
        .unwrap_or_else(|| panic!("second prepare did not stage: {prepared}"))
        .to_owned();
    assert_eq!(
        client.ask("skills:discard", json!([token]))["value"],
        json!(true)
    );
    assert_eq!(
        client.ask("skills:discard", json!([token]))["value"],
        json!(false)
    );
    let invalid = client.ask("skills:prepare", json!(["not a link", ""]));
    assert!(invalid["value"]["error"].is_string());

    server_thread.join().unwrap();
    server.set_enabled(false).unwrap();
}

fn serve_http(
    body: String,
    content_type: &'static str,
    requests: usize,
) -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        for stream in listener.incoming().take(requests) {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (port, handle)
}

#[test]
fn rules_channels_manage_store_project_log_and_claude_imports() {
    let fixture = Fixture::new("rules");
    let folder = fixture.base.join("project");
    fs::create_dir_all(folder.join(".claude")).unwrap();
    fs::write(
        folder.join(".claude/settings.json"),
        json!({"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"echo project"}]}]}})
            .to_string(),
    )
    .unwrap();
    let home = fixture.profile.join("home");
    fs::create_dir_all(home.join(".claude")).unwrap();
    fs::write(
        home.join(".claude/settings.local.json"),
        json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":"echo user"}]}]}})
            .to_string(),
    )
    .unwrap();
    let bridge = Arc::new(Bridge::new());
    register_store(&bridge, fixture.store.clone());
    web_channels::register(&bridge, fixture.profile.clone(), fixture.store.clone());
    let (server, address) = fixture.server(bridge);
    let mut client = Client::connect(&address);

    let rules_file = fixture.profile.join("home/Scoria/rules.json");
    let rules_read = client.ask("rules:read", json!([]));
    assert_eq!(rules_read["ok"], true, "{rules_read}");
    assert_eq!(
        rules_read["value"]["file"],
        json!(rules_file.to_string_lossy())
    );
    assert_eq!(rules_read["value"]["rules"], json!([]));
    assert!(rules_read["value"].get("hooks").is_none());
    assert_eq!(
        client.ask("rules:file", json!([]))["value"],
        json!(rules_file.to_string_lossy())
    );
    assert_eq!(
        client.ask("rules:write", json!(["not an array"]))["value"],
        Value::Null
    );
    let rules = json!([{"id":"r1","name":"Block shell","when":"PreToolUse"}]);
    let wrote = client.ask("rules:write", json!([rules.clone()]));
    assert_eq!(wrote["ok"], true, "{wrote}");
    assert_eq!(wrote["value"]["rules"], rules);
    let changed = client.wait_for(|value| value.get("channel") == Some(&json!("rules:changed")));
    assert_eq!(changed["args"], json!([]));
    let saved = read(rules_file.clone());
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["rules"], rules);

    let logged = client.ask("rules:log", json!([{"event":"PreToolUse","rule":"r1"}]));
    assert_eq!(logged["value"], Value::Null);
    let journal = client.ask("rules:journal", json!([0]));
    let entries = journal["value"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["event"], "PreToolUse");
    assert!(entries[0]["at"].as_i64().unwrap() > 0);

    assert_eq!(
        client.ask("rules:project", json!(["relative/path"]))["value"],
        json!({"rules": []})
    );
    let folder_text = folder.to_string_lossy().to_string();
    let project = client.ask(
        "rules:write-project",
        json!([folder_text, [{"id":"p1","name":"Project rule","when":"Stop"}]]),
    );
    assert_eq!(project["ok"], true, "{project}");
    assert_eq!(project["value"]["rules"][0]["id"], "p1");
    assert_eq!(project["value"]["trusted"], true);
    let trusted = client.ask("rules:trust", json!([folder_text]));
    assert_eq!(trusted["value"]["trusted"], true);
    assert_eq!(
        client.ask("rules:trust", json!(["relative"]))["value"],
        Value::Null
    );

    let claude = client.ask("rules:claude", json!([folder_text]));
    let imports = claude["value"].as_array().unwrap();
    assert!(
        imports
            .iter()
            .any(|item| item["scope"] == "project" && item["hooks"]["PreToolUse"].is_array())
    );
    assert!(
        imports
            .iter()
            .any(|item| item["scope"] == "user" && item["hooks"]["Stop"].is_array())
    );

    let run = client.ask(
        "rules:run",
        json!(["job-1", {"type":"command","command":"echo hi"}, {}, {}]),
    );
    assert_eq!(run["value"]["code"], Value::Null);
    assert!(
        run["value"]["error"]
            .as_str()
            .unwrap()
            .contains("native app window")
    );
    assert_eq!(
        client.ask("rules:cancel", json!(["job-1"]))["value"],
        Value::Null
    );

    server.set_enabled(false).unwrap();
}

fn feed_ics() -> String {
    "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Team Calendar\r\nBEGIN:VEVENT\r\nUID:evt-1\r\nSUMMARY:Feed event\r\nDTSTART:20261222T100000Z\r\nDTEND:20261222T110000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".to_owned()
}

#[test]
fn calendar_feeds_subscribe_copy_refresh_and_remove_through_loopback_http() {
    let fixture = Fixture::new("feeds");
    let (port, server_thread) = serve_http(feed_ics(), "text/calendar", 4);
    let url = format!("http://127.0.0.1:{port}/team.ics");
    let bridge = Arc::new(Bridge::new());
    register_store(&bridge, fixture.store.clone());
    web_channels::register(&bridge, fixture.profile.clone(), fixture.store.clone());
    let (server, address) = fixture.server(bridge);
    let mut client = Client::connect(&address);

    let added = client.ask("calendar:feed", json!([{"url": url, "tone": "green"}]));
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(added["value"]["feed"]["name"], "Team Calendar");
    assert_eq!(added["value"]["feed"]["tone"], "green");
    assert_eq!(added["value"]["feed"]["on"], true);
    assert_eq!(
        added["value"]["feed"]["entries"].as_array().unwrap().len(),
        1
    );
    assert_eq!(added["value"]["feed"]["entries"][0]["title"], "Feed event");
    assert_eq!(added["value"]["feed"]["entries"][0]["uid"], "evt-1");
    let feed_id = added["value"]["feed"]["id"].as_str().unwrap().to_owned();
    let changed = client.wait_for(|value| {
        value.get("channel") == Some(&json!("calendar:changed"))
            && value["args"][0]["feeds"][0]["entries"]
                .as_array()
                .is_some_and(|entries| entries.len() == 1)
    });
    assert_eq!(changed["args"][0]["feeds"][0]["name"], "Team Calendar");

    let view = client.ask("calendar:get", json!([]));
    assert_eq!(
        view["value"]["feeds"][0]["entries"][0]["title"],
        "Feed event"
    );

    let same = client.ask("calendar:feed", json!([{"url": url}]));
    assert_eq!(same["value"], json!({"error": "same"}));

    let copied = client.ask("calendar:feed", json!([{"url": url, "copy": true}]));
    assert_eq!(copied["value"]["added"], 1);
    assert_eq!(copied["value"]["name"], "Team Calendar");
    let view = client.ask("calendar:get", json!([]));
    assert_eq!(view["value"]["items"][0]["title"], "Feed event");

    let refreshed = client.ask("calendar:feed-refresh", json!([feed_id]));
    assert_eq!(refreshed["value"]["feed"]["error"], "");
    assert!(refreshed["value"]["feed"]["fetched"].as_i64().unwrap() > 0);

    let off = client.ask(
        "calendar:feed-update",
        json!([feed_id, {"name":"Renamed","tone":"blue","on":false}]),
    );
    assert_eq!(off["value"]["feed"]["name"], "Renamed");
    let view = client.ask("calendar:get", json!([]));
    assert_eq!(view["value"]["feeds"][0]["entries"], json!([]));
    let _ = client.ask("calendar:feed-update", json!([feed_id, {"on": true}]));
    let view = client.ask("calendar:get", json!([]));
    assert_eq!(
        view["value"]["feeds"][0]["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    assert_eq!(
        client.ask("calendar:feed-remove", json!([feed_id]))["value"],
        json!({"ok": true})
    );
    let view = client.ask("calendar:get", json!([]));
    assert_eq!(view["value"]["feeds"], json!([]));
    assert!(
        read(fixture.profile.join("store/calendar-feeds.json"))
            .as_object()
            .unwrap()
            .is_empty()
    );

    let invalid = client.ask("calendar:feed", json!([{"url": "file:///tmp/x.ics"}]));
    assert_eq!(invalid["value"], json!({"error": "address"}));

    server_thread.join().unwrap();
    server.set_enabled(false).unwrap();
}

#[test]
fn llm_steps_cache_and_unknown_provider_shapes_and_loopback_models() {
    let fixture = Fixture::new("llm");
    let now = chrono::Utc::now().timestamp_millis();
    let cached = json!({
        "version": 2,
        "at": now,
        "models": {"anthropic/claude-test": {"steps": [100000], "price": {"in": 0.000001, "over": []}}},
    });
    fs::write(
        fixture.profile.join("model-prices.json"),
        cached.to_string(),
    )
    .unwrap();
    let bridge = Arc::new(Bridge::new());
    register_store(&bridge, fixture.store.clone());
    web_channels::register(&bridge, fixture.profile.clone(), fixture.store.clone());
    let (server, address) = fixture.server(bridge);
    let mut client = Client::connect(&address);

    let steps = client.ask("llm:steps", json!([]));
    assert_eq!(steps["ok"], true, "{steps}");
    assert_eq!(steps["value"], cached);
    assert_eq!(
        client.ask("llm:models", json!(["unknown", "", {}]))["value"],
        json!({"models": []})
    );
    assert_eq!(
        client.ask("llm:account", json!(["basalt", "", {}]))["value"],
        Value::Null
    );
    assert_eq!(
        client.ask("llm:speed", json!(["openai", "", "gpt-x"]))["value"],
        json!({"fast": false})
    );
    assert_eq!(
        client.ask("llm:image", json!([]))["value"]["error"],
        "Image generation is only available in the app window."
    );
    assert_eq!(
        client.ask("mcp:parse-json", json!(["{bad json"]))["value"],
        json!([])
    );
    let parsed = client.ask(
        "mcp:parse-json",
        json!([r#"{"mcpServers":{"demo":{"command":"echo","args":["hi"]}}}"#]),
    );
    assert_eq!(parsed["value"][0]["name"], "demo");
    assert_eq!(parsed["value"][0]["transport"], "stdio");

    let (models_port, models_thread) = serve_http(
        json!({"data":[{"id":"fixture-model"}]}).to_string(),
        "application/json",
        1,
    );
    let base = format!("http://127.0.0.1:{models_port}/v1");
    let models = client.ask(
        "llm:models",
        json!(["custom", "", {"address": base, "names": ["manual-model"]}]),
    );
    assert_eq!(models["ok"], true, "{models}");
    let listed = models["value"]["models"].as_array().unwrap();
    assert!(
        listed
            .iter()
            .any(|model| model["api"] == "fixture-model" || model["id"] == "custom:fixture-model")
    );
    models_thread.join().unwrap();

    server.set_enabled(false).unwrap();
}
