//! Source-compatible external file scope with mode/approval boundaries.
use scoria::{
    agent::{self, AgentContext, AgentEvent},
    permissions::store::Grants,
    permissions::{self, Mode, Platform},
    providers::ProviderConfig,
    store::Store,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::atomic::AtomicBool,
    thread,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let base =
            std::env::temp_dir().join(format!("scoria-external-scope-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(base.join("workspace")).unwrap();
        fs::create_dir_all(base.join("profile")).unwrap();
        fs::create_dir_all(base.join("outside")).unwrap();
        Self(base)
    }
    fn workspace(&self) -> PathBuf {
        self.0.join("workspace")
    }
    fn profile(&self) -> PathBuf {
        self.0.join("profile")
    }
    fn outside(&self) -> PathBuf {
        self.0.join("outside")
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn server(replies: Vec<Value>) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            let (start, length);
            loop {
                let count = socket.read(&mut buffer).unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&buffer[..count]);
                if let Some(at) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..at]);
                    let content_length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|value| value.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= at + 4 + content_length {
                        start = at + 4;
                        length = content_length;
                        break;
                    }
                }
            }
            requests.push(serde_json::from_slice(&bytes[start..start + length]).unwrap());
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

fn tool_call(name: &str, arguments: &Value) -> Value {
    json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "call-one",
                    "type": "function",
                    "function": {"name": name, "arguments": arguments.to_string()}
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": {"total_tokens": 4}
    })
}

fn done() -> Value {
    json!({
        "choices": [{"message": {"content": "Finished"}, "finish_reason": "stop"}],
        "usage": {"total_tokens": 2}
    })
}

struct Outcome {
    approvals: Vec<Value>,
    tool: String,
}

fn run_tool(
    fixture: &Fixture,
    mode: Mode,
    grants: Option<Grants>,
    name: &str,
    arguments: &Value,
    approve: impl Fn(&Value) -> bool,
) -> Outcome {
    let (address, peer) = server(vec![tool_call(name, arguments), done()]);
    let scope = AgentContext {
        project: false,
        plans: None,
        questions: None,
        quiet: false,
        rules: None,
        compaction: None,
        cwd: fixture.workspace(),
        private_root: fixture.profile(),
        permission_mode: permissions::ModeHandle::new(mode),
        permission_grants: grants,
        mcp: Default::default(),
        skills: None,
        routines: None,
        helpers: None,
    };
    let config = ProviderConfig {
        id: "custom".into(),
        model: "fixture".into(),
        base_url: address,
        ..Default::default()
    };
    let mut approvals = Vec::new();
    agent::run(
        &config,
        &[json!({"role": "user", "content": "Use the file tool"})],
        "Fixture",
        &scope,
        |event| {
            if let AgentEvent::Approval {
                name,
                arguments,
                about,
                reply,
                ..
            } = event
            {
                let allow = approve(&arguments);
                approvals.push(json!({
                    "name": name,
                    "arguments": arguments,
                    "about": *about,
                    "allowed": allow
                }));
                reply.send(allow).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = peer.join().unwrap();
    let tool = requests.last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|message| message["role"] == "tool")
        .filter_map(|message| message["content"].as_str())
        .next_back()
        .unwrap_or_default()
        .to_owned();
    Outcome { approvals, tool }
}

fn approval_rule(fixture: &Fixture, name: &str, arguments: &Value) -> String {
    permissions::approval::rule(
        Platform::native(),
        name,
        arguments,
        &fixture.workspace().to_string_lossy(),
    )
    .expect("approval rule")
    .key
}

#[test]
fn ask_external_read_and_write_require_approval_each_time() {
    let fixture = Fixture::new();
    fs::write(fixture.outside().join("data.txt"), "outside secret").unwrap();
    let read_args = json!({"path": "../outside/data.txt"});

    let denied = run_tool(&fixture, Mode::Ask, None, "read_file", &read_args, |_| {
        false
    });
    assert_eq!(denied.approvals.len(), 1);
    assert_eq!(denied.approvals[0]["name"], "read_file");
    assert_eq!(denied.approvals[0]["about"]["effect"], "read");
    assert!(denied.tool.contains("declined"));
    assert!(!denied.tool.contains("outside secret"));

    let allowed = run_tool(&fixture, Mode::Ask, None, "read_file", &read_args, |_| true);
    assert_eq!(allowed.approvals.len(), 1);
    let parsed: Value = serde_json::from_str(&allowed.tool).unwrap();
    assert_eq!(parsed["text"], "outside secret");

    fs::write(fixture.outside().join("second.txt"), "second secret").unwrap();
    let changed = run_tool(
        &fixture,
        Mode::Ask,
        None,
        "read_file",
        &json!({"path": "../outside/second.txt"}),
        |_| true,
    );
    assert_eq!(changed.approvals.len(), 1);
    assert!(changed.tool.contains("second secret"));

    let write_args = json!({"path": "../outside/new.txt", "content": "written"});
    let refused = run_tool(&fixture, Mode::Ask, None, "write_file", &write_args, |_| {
        false
    });
    assert_eq!(refused.approvals.len(), 1);
    assert!(refused.tool.contains("declined"));
    assert!(!fixture.outside().join("new.txt").exists());

    let accepted = run_tool(&fixture, Mode::Ask, None, "write_file", &write_args, |_| {
        true
    });
    assert_eq!(accepted.approvals.len(), 1);
    assert_eq!(accepted.approvals[0]["about"]["effect"], "change");
    assert_eq!(
        fs::read_to_string(fixture.outside().join("new.txt")).unwrap(),
        "written"
    );
}

#[test]
fn saved_always_allow_is_exact_for_an_outside_file() {
    let fixture = Fixture::new();
    let store = Store::new(fixture.profile().join("store"));
    store
        .write("index", &json!({"chats": [{"id": "chat-one"}]}))
        .unwrap();
    let grants = Grants::new(store, "chat-one".into(), None);
    let first = json!({"path": "../outside/granted.txt", "content": "granted"});
    let rule = approval_rule(&fixture, "write_file", &first);
    grants.allow(&rule, &AtomicBool::new(false)).unwrap();

    let saved = run_tool(
        &fixture,
        Mode::Ask,
        Some(grants.clone()),
        "write_file",
        &first,
        |_| panic!("saved grant must skip the approval card"),
    );
    assert!(saved.approvals.is_empty());
    assert_eq!(
        fs::read_to_string(fixture.outside().join("granted.txt")).unwrap(),
        "granted"
    );

    let other = json!({"path": "../outside/other.txt", "content": "other"});
    assert_ne!(rule, approval_rule(&fixture, "write_file", &other));
    let refused = run_tool(
        &fixture,
        Mode::Ask,
        Some(grants),
        "write_file",
        &other,
        |_| false,
    );
    assert_eq!(refused.approvals.len(), 1);
    assert!(!fixture.outside().join("other.txt").exists());
}

#[test]
fn auto_allows_external_reads_but_never_private_profile_data() {
    let fixture = Fixture::new();
    fs::write(fixture.outside().join("data.txt"), "outside secret").unwrap();
    fs::write(fixture.profile().join("secret.txt"), "PRIVATE PROFILE DATA").unwrap();

    let read = run_tool(
        &fixture,
        Mode::Auto,
        None,
        "read_file",
        &json!({"path": "../outside/data.txt"}),
        |_| panic!("Auto read outside the project must not ask"),
    );
    assert!(read.approvals.is_empty());
    assert!(read.tool.contains("outside secret"));

    let private_args = json!({"path": fixture.profile().join("secret.txt").to_string_lossy()});
    let private = run_tool(
        &fixture,
        Mode::Auto,
        None,
        "read_file",
        &private_args,
        |_| panic!("private path must be refused by execution, not approved"),
    );
    assert!(private.approvals.is_empty());
    assert!(private.tool.contains("Application data is private"));
    assert!(!private.tool.contains("PRIVATE PROFILE DATA"));

    let write_args = json!({"path": "../outside/auto.txt", "content": "auto"});
    let refused = run_tool(
        &fixture,
        Mode::Auto,
        None,
        "write_file",
        &write_args,
        |_| false,
    );
    assert_eq!(refused.approvals.len(), 1);
    assert!(!fixture.outside().join("auto.txt").exists());
    let accepted = run_tool(
        &fixture,
        Mode::Auto,
        None,
        "write_file",
        &write_args,
        |_| true,
    );
    assert_eq!(accepted.approvals.len(), 1);
    assert_eq!(
        fs::read_to_string(fixture.outside().join("auto.txt")).unwrap(),
        "auto"
    );

    let full = run_tool(
        &fixture,
        Mode::Full,
        None,
        "write_file",
        &json!({"path": "../outside/full.txt", "content": "full"}),
        |_| panic!("Full mode must not ask"),
    );
    assert!(full.approvals.is_empty());
    assert_eq!(
        fs::read_to_string(fixture.outside().join("full.txt")).unwrap(),
        "full"
    );
    let private_escape = json!({
        "path": fixture.profile().join("written.txt").to_string_lossy(),
        "content": "no"
    });
    let blocked = run_tool(
        &fixture,
        Mode::Full,
        None,
        "write_file",
        &private_escape,
        |_| panic!("Full mode must not ask"),
    );
    assert!(blocked.tool.contains("Application data is private"));
    assert!(!fixture.profile().join("written.txt").exists());
}

#[cfg(unix)]
#[test]
fn outside_write_through_a_symlink_requires_approval_for_the_real_target() {
    let fixture = Fixture::new();
    let target = fixture.outside().join("target.txt");
    fs::write(&target, "before").unwrap();
    std::os::unix::fs::symlink(&target, fixture.workspace().join("link.txt")).unwrap();
    std::os::unix::fs::symlink(fixture.outside(), fixture.workspace().join("linkdir")).unwrap();

    let direct = json!({"path": "link.txt", "content": "after"});
    let refused = run_tool(&fixture, Mode::Auto, None, "write_file", &direct, |_| false);
    assert_eq!(refused.approvals.len(), 1);
    assert_eq!(
        refused.approvals[0]["arguments"]["path"],
        json!(target.to_string_lossy())
    );
    assert_eq!(fs::read_to_string(&target).unwrap(), "before");

    let accepted = run_tool(&fixture, Mode::Auto, None, "write_file", &direct, |_| true);
    assert_eq!(accepted.approvals.len(), 1);
    assert_eq!(fs::read_to_string(&target).unwrap(), "after");

    let nested = json!({"path": "linkdir/new.txt", "content": "nested"});
    let real_nested = fixture.outside().join("new.txt");
    let refused = run_tool(&fixture, Mode::Ask, None, "write_file", &nested, |_| false);
    assert_eq!(refused.approvals.len(), 1);
    assert_eq!(
        refused.approvals[0]["arguments"]["path"],
        json!(real_nested.to_string_lossy())
    );
    assert!(!real_nested.exists());
    let accepted = run_tool(&fixture, Mode::Ask, None, "write_file", &nested, |_| true);
    assert_eq!(accepted.approvals.len(), 1);
    assert_eq!(fs::read_to_string(&real_nested).unwrap(), "nested");

    // Direct execution still refuses a workspace link that leaves the project.
    let escaped = scoria::tools::run(
        "write_file",
        &json!({"path": "link.txt", "content": "direct"}),
        &fixture.workspace(),
        &fixture.profile(),
        true,
    );
    assert!(escaped.is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "after");
}
