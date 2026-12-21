use scoria::commands::{self, Commands, servers};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
fn oracle(cases: &[Value]) -> Vec<bool> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/command-servers.cjs"))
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
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn agent_owned_command_records_actual_server_evidence_and_exact_source_note() {
    use std::io::Read;
    let fixture = Fixture::new();
    let context = scoria::agent::PlanContext {
        chat: "owned-server-agent".into(),
        ..Default::default()
    };
    let owner = context.bind_commands().unwrap().unwrap();
    let scope = scoria::agent::AgentContext {
        plans: Some(context.clone()),
        questions: None,
        quiet: false,
        rules: None,
        compaction: None,
        project: false,
        cwd: fixture.workspace(),
        private_root: fixture.root.join("private"),
        permission_mode: scoria::permissions::ModeHandle::new(scoria::permissions::Mode::Ask),
        permission_grants: None,
        mcp: Default::default(),
        skills: None,
        routines: None,
        helpers: None,
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let config = scoria::providers::ProviderConfig {
        id: "custom".into(),
        model: "owned-server".into(),
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        ..Default::default()
    };
    let args = fixture.args(false);
    let peer = std::thread::spawn(move || {
        let replies = [
            json!({"choices":[{"message":{"content":"Working","tool_calls":[{"id":"shell","type":"function","function":{"name":commands::shell_name(),"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]}),
            json!({"choices":[{"message":{"content":"Waiting","tool_calls":[{"id":"wait","type":"function","function":{"name":"plan","arguments":json!({"action":"wait","reason":"Owned server is ready for review"}).to_string()}}]},"finish_reason":"tool_calls"}]}),
            json!({"choices":[{"message":{"content":"The owned server is ready."},"finish_reason":"stop"}]}),
        ];
        let mut requests = vec![];
        for reply in replies {
            let until = Instant::now() + Duration::from_secs(10);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < until);
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = vec![];
            let mut buf = [0; 4096];
            loop {
                let n = socket.read(&mut buf).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
                if let Some(at) = bytes.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let length = String::from_utf8_lossy(&bytes[..at])
                        .lines()
                        .find_map(|line| {
                            line.split_once(':')
                                .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                                .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    if bytes.len() >= at + 4 + length {
                        requests.push(
                            serde_json::from_slice::<Value>(&bytes[at + 4..at + 4 + length])
                                .unwrap(),
                        );
                        break;
                    }
                }
            }
            let body = reply.to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
        requests
    });
    let initial = vec![
        json!({"role":"assistant","plan":{"id":"server-plan","made":1,"steps":[{"text":"Open owned server","state":"open"}],"wait":""}}),
        json!({"role":"user","content":"Start the owned fixture server."}),
    ];
    let cancel = AtomicBool::new(false);
    let result = scoria::agent::run(
        &config,
        &initial,
        "Owned listener fixture",
        &scope,
        |event| {
            if let scoria::agent::AgentEvent::Approval { reply, .. } = event {
                reply.send(true).unwrap();
            }
        },
        &cancel,
    )
    .unwrap();
    let requests = peer.join().unwrap();
    assert_eq!(requests.len(), 3);
    let ready = fixture.ready();
    let port = ready["port"].as_u64().unwrap() as u16;
    let messages = result["messages"].as_array().unwrap();
    let wire = messages
        .iter()
        .find(|message| message["name"] == commands::shell_name() && message["role"] == "tool")
        .unwrap()["content"]
        .as_str()
        .unwrap();
    let (done, _) = wire.split_once("\n\nNote from the app:").unwrap();
    let mut source = Command::new("node")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/command-after.cjs"))
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    source
        .stdin
        .take()
        .unwrap()
        .write_all(
            json!([{"before":[],"after":[port],"done":done}])
                .to_string()
                .as_bytes(),
        )
        .unwrap();
    let output = source.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(wire, expected[0]["done"].as_str().unwrap());
    let state = context.state.lock().unwrap();
    assert!(
        state
            .journal
            .log
            .iter()
            .any(|event| event["kind"] == "server" && event["port"] == port)
    );
    drop(state);
    assert_eq!(
        owner
            .ports(&cancel, Instant::now() + Duration::from_secs(1))
            .unwrap(),
        vec![port]
    );
    context.revoke_commands();
    fixture.stop();
}
#[test]
fn actual_source_server_classifier_matches_unicode_boundaries_flags_and_coercions() {
    let mut cases = vec![];
    let phrases = [
        "Start-Process node",
        "start-process node",
        "nohup python3 server.py &",
        "npm run dev",
        "pnpm start",
        "yarn serve",
        "bun preview",
        "npx vite",
        "npx serve",
        "npx http-server",
        "npx next",
        "vite --host",
        "next dev",
        "next start",
        "http-server",
        "live-server",
        "webpack serve",
        "uvicorn main:app",
        "gunicorn app",
        "flask run",
        "php -S 127.0.0.1:1",
        "rails s",
        "rails server",
        "python3 -m http.server",
        "python3 manage.py runserver",
        "echo hello &",
        "echo hello &\nnext step",
        "echo hello &\u{2028}next step",
        "echo hello &\u{2029}next step",
        "echo hello &\u{85}next step",
        "echo hello &\u{feff}",
        "read file",
        "npm run test",
        "server",
        "StartxProcess",
        "prenohup",
        "npm runner dev",
        "npm run develop",
        "hello viteSuffix",
        "hello ſtart-process",
        "😀uvicorn app",
    ];
    for name in ["run_bash", "run_zsh", "run_powershell", "git"] {
        for phrase in phrases {
            for prefix in ["", "é", "_", "\u{feff}", "\n"] {
                cases.push(json!({"name":name,"args":{"command":format!("{prefix}{phrase}")}}));
            }
        }
    }
    for command in [
        Value::Null,
        json!(false),
        json!(0),
        json!(1),
        json!(""),
        json!(["npm", "dev"]),
        json!({"text":"http.server"}),
    ] {
        cases.push(json!({"name":"run_bash","args":{"command":command}}));
    }
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        assert_eq!(
            servers::server_command(
                case["name"].as_str().unwrap(),
                &case["args"],
                &AtomicBool::new(false),
                Instant::now() + Duration::from_secs(1)
            )
            .unwrap(),
            expected,
            "{case}"
        );
    }
    let cancelled = AtomicBool::new(true);
    assert!(
        servers::server_command(
            "run_bash",
            &json!({"command":"http.server"}),
            &cancelled,
            Instant::now() + Duration::from_secs(1)
        )
        .is_err()
    );
    assert!(
        servers::server_command(
            "run_bash",
            &json!({}),
            &AtomicBool::new(false),
            Instant::now() - Duration::from_secs(1)
        )
        .is_err()
    );
}

#[cfg(target_os = "linux")]
struct Fixture {
    root: PathBuf,
}
#[cfg(target_os = "linux")]
impl Fixture {
    fn new() -> Self {
        static SUBREAPER: std::sync::Once = std::sync::Once::new();
        SUBREAPER.call_once(|| {
            assert_eq!(
                unsafe { nix::libc::prctl(nix::libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0) },
                0
            );
        });
        let root =
            std::env::temp_dir().join(format!("scoria-owned-listener-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("workspace")).unwrap();
        std::fs::write(
            root.join("workspace/http.server-owned.py"),
            r#"import json,os,socket,sys,time
from pathlib import Path
server=socket.socket();server.bind(('127.0.0.1',0));server.listen()
Path(sys.argv[1]).write_text(json.dumps({'pid':os.getpid(),'port':server.getsockname()[1]}))
while not Path(sys.argv[2]).exists():time.sleep(.01)
server.close()
"#,
        )
        .unwrap();
        Self { root }
    }
    fn workspace(&self) -> PathBuf {
        self.root.join("workspace")
    }
    fn args(&self, foreground: bool) -> Value {
        let script = self.workspace().join("http.server-owned.py");
        let ready = self.root.join("ready.json");
        let stop = self.root.join("stop");
        json!({"command":format!("python3 '{}' '{}' '{}' {}",script.display(),ready.display(),stop.display(),if foreground{""}else{">/dev/null 2>&1 & printf 'unchanged output'"})})
    }
    fn ready(&self) -> Value {
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            if let Ok(text) = std::fs::read_to_string(self.root.join("ready.json"))
                && let Ok(value) = serde_json::from_str(&text)
            {
                return value;
            }
            assert!(
                Instant::now() < until,
                "Owned fixture listener did not start"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn stop(&self) {
        let _ = std::fs::write(self.root.join("stop"), []);
        if let Ok(text) = std::fs::read_to_string(self.root.join("ready.json"))
            && let Ok(value) = serde_json::from_str::<Value>(&text)
            && let Some(pid) = value["pid"].as_u64()
        {
            let until = Instant::now() + Duration::from_secs(3);
            loop {
                let mut status = 0;
                let got =
                    unsafe { nix::libc::waitpid(pid as i32, &mut status, nix::libc::WNOHANG) };
                if got == pid as i32 || got < 0 {
                    break;
                }
                if Instant::now() >= until {
                    unsafe {
                        nix::libc::kill(pid as i32, nix::libc::SIGKILL);
                        nix::libc::waitpid(pid as i32, &mut status, 0);
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
}
#[cfg(target_os = "linux")]
impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}
#[cfg(target_os = "linux")]
fn running(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|text| {
            text.rsplit_once(')')
                .map(|(_, tail)| !matches!(tail.trim().as_bytes().first(), Some(b'Z' | b'X')))
        })
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn owned_background_listener_is_conversation_scoped_and_survives_shutdown() {
    let fixture = Fixture::new();
    let manager = Commands::default();
    let owner = manager.server_owner("chat-one").unwrap();
    let unrelated = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let other = manager.server_owner("chat-two").unwrap();
    let cancel = AtomicBool::new(false);
    let result = manager
        .execute_owned(
            &owner,
            commands::shell_name(),
            &fixture.args(false),
            &fixture.workspace(),
            &fixture.root.join("private"),
            true,
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(result["code"], 0);
    assert_eq!(result["output"], "unchanged output");
    assert!(
        result.get("nativeServerObservationError").is_none(),
        "{result}"
    );
    let ready = fixture.ready();
    let port = ready["port"].as_u64().unwrap() as u16;
    assert_ne!(port, unrelated.local_addr().unwrap().port());
    assert_eq!(
        owner
            .ports(&cancel, Instant::now() + Duration::from_secs(2))
            .unwrap(),
        vec![port]
    );
    assert_eq!(result["nativeServerPorts"], json!([port]));
    let repeated = manager
        .execute_owned(
            &owner,
            commands::shell_name(),
            &json!({"command":"printf 'unchanged again' # http.server"}),
            &fixture.workspace(),
            &fixture.root.join("private"),
            true,
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(repeated["output"], "unchanged again");
    assert_eq!(repeated["code"], 0);
    assert_eq!(
        repeated["nativeServerPorts"],
        json!([]),
        "An existing conversation listener must not be attributed to a later command"
    );
    assert!(
        other
            .ports(&cancel, Instant::now() + Duration::from_secs(1))
            .unwrap()
            .is_empty()
    );
    manager.shutdown().await;
    assert!(
        owner
            .ports(&cancel, Instant::now() + Duration::from_secs(1))
            .is_err()
    );
    assert!(
        running(ready["pid"].as_u64().unwrap() as u32),
        "Read-only registry retained kill authority after leader exit"
    );
    fixture.stop();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn exited_listener_releases_journal_pin_and_is_removed() {
    let fixture = Fixture::new();
    let manager = Commands::default();
    let pin = Arc::new(());
    let erased: Arc<dyn servers::KeepAlive> = pin.clone();
    let owner = manager
        .server_owner_with_pin("owned", Arc::downgrade(&erased))
        .unwrap();
    drop(erased);
    assert_eq!(Arc::strong_count(&pin), 1);
    let cancel = AtomicBool::new(false);
    let result = manager
        .execute_owned(
            &owner,
            commands::shell_name(),
            &fixture.args(false),
            &fixture.workspace(),
            &fixture.root.join("private"),
            true,
            &cancel,
        )
        .await
        .unwrap();
    assert!(
        result.get("nativeServerObservationError").is_none(),
        "{result}"
    );
    assert!(Arc::strong_count(&pin) > 1);
    fixture.stop();
    assert!(
        owner
            .ports(&cancel, Instant::now() + Duration::from_secs(1))
            .unwrap()
            .is_empty()
    );
    assert_eq!(Arc::strong_count(&pin), 1);
    manager.shutdown().await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn revocation_releases_journal_and_rejects_stale_clones_without_killing_server() {
    let fixture = Fixture::new();
    let manager = Commands::default();
    let pin = Arc::new(());
    let erased: Arc<dyn servers::KeepAlive> = pin.clone();
    let owner = manager
        .server_owner_with_pin("revocable", Arc::downgrade(&erased))
        .unwrap();
    drop(erased);
    let stale = owner.clone();
    let cancel = AtomicBool::new(false);
    let result = manager
        .execute_owned(
            &owner,
            commands::shell_name(),
            &fixture.args(false),
            &fixture.workspace(),
            &fixture.root.join("private"),
            true,
            &cancel,
        )
        .await
        .unwrap();
    assert!(
        result.get("nativeServerObservationError").is_none(),
        "{result}"
    );
    let ready = fixture.ready();
    assert!(Arc::strong_count(&pin) > 1);
    owner.revoke();
    assert_eq!(Arc::strong_count(&pin), 1);
    assert!(!stale.active());
    assert!(
        stale
            .ports(&cancel, Instant::now() + Duration::from_secs(1))
            .is_err()
    );
    let marker = fixture.workspace().join("must-not-run");
    assert!(
        manager
            .execute_owned(
                &stale,
                commands::shell_name(),
                &json!({"command":"touch must-not-run"}),
                &fixture.workspace(),
                &fixture.root.join("private"),
                true,
                &cancel
            )
            .await
            .is_err()
    );
    assert!(!marker.exists());
    let replacement = manager.server_owner("revocable").unwrap();
    assert!(
        replacement
            .ports(&cancel, Instant::now() + Duration::from_secs(1))
            .unwrap()
            .is_empty()
    );
    assert!(running(ready["pid"].as_u64().unwrap() as u32));
    manager.shutdown().await;
    assert!(running(ready["pid"].as_u64().unwrap() as u32));
    fixture.stop();
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_after_normal_leader_exit_never_revives_kill_authority() {
    let fixture = Fixture::new();
    let manager = Commands::default();
    let owner = manager.server_owner("owned").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let leader = fixture.root.join("leader.pid");
    let mut args = fixture.args(false);
    let command = args["command"]
        .as_str()
        .unwrap()
        .replace(">/dev/null 2>&1 &", "&");
    args["command"] = json!(format!("printf %s $$ > '{}'; {command}", leader.display()));
    let stop = cancel.clone();
    let observer = std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            if let Ok(text) = std::fs::read_to_string(&leader)
                && let Ok(pid) = text.parse::<u32>()
                && let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat"))
                && stat
                    .rsplit_once(')')
                    .is_some_and(|(_, tail)| tail.trim().starts_with('Z'))
            {
                stop.store(true, Ordering::Release);
                break;
            }
            assert!(
                Instant::now() < until,
                "Observed leader did not reach its reserved exit state"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    });
    let result = manager
        .execute_owned(
            &owner,
            commands::shell_name(),
            &args,
            &fixture.workspace(),
            &fixture.root.join("private"),
            true,
            &cancel,
        )
        .await
        .unwrap();
    observer.join().unwrap();
    assert_eq!(result["code"], 0);
    assert_eq!(result["cancelled"], true);
    let ready = fixture.ready();
    assert!(
        running(ready["pid"].as_u64().unwrap() as u32),
        "A completed leader's group kept late kill authority"
    );
    manager.shutdown().await;
    assert!(running(ready["pid"].as_u64().unwrap() as u32));
    fixture.stop();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn exact_stdout_status_approval_and_foreign_owner_guards_are_preserved() {
    let fixture = Fixture::new();
    let manager = Commands::default();
    let owner = manager.server_owner("owned").unwrap();
    let foreign = Commands::default().server_owner("foreign").unwrap();
    let cancel = AtomicBool::new(false);
    for (command, expected, code) in [
        (
            "printf 'unchanged stdout'; false # http.server",
            "unchanged stdout",
            1,
        ),
        (
            "printf 'unchanged stderr' >&2; false # http.server",
            "unchanged stderr",
            1,
        ),
        (
            "printf 'early exit'; exit 23 # http.server",
            "early exit",
            23,
        ),
    ] {
        let result = manager
            .execute_owned(
                &owner,
                commands::shell_name(),
                &json!({"command":command}),
                &fixture.workspace(),
                &fixture.root.join("private"),
                true,
                &cancel,
            )
            .await
            .unwrap();
        assert_eq!(result["output"], expected);
        assert_eq!(result["code"], code);
        assert!(
            owner
                .ports(&cancel, Instant::now() + Duration::from_secs(1))
                .unwrap()
                .is_empty()
        );
    }
    let args = json!({"command":"touch SHOULD_NOT_EXIST"});
    assert!(
        manager
            .execute_owned(
                &foreign,
                commands::shell_name(),
                &args,
                &fixture.workspace(),
                &fixture.root.join("private"),
                true,
                &cancel
            )
            .await
            .is_err()
    );
    assert!(
        manager
            .execute_owned(
                &owner,
                commands::shell_name(),
                &args,
                &fixture.workspace(),
                &fixture.root.join("private"),
                false,
                &cancel
            )
            .await
            .is_err()
    );
    assert!(!fixture.workspace().join("SHOULD_NOT_EXIST").exists());
    manager.shutdown().await;
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_before_exit_reaps_active_owned_server_and_admits_no_listener() {
    let fixture = Arc::new(Fixture::new());
    let manager = Commands::default();
    let owner = manager.server_owner("owned").unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let stop = cancel.clone();
    let path = fixture.root.join("ready.json");
    let thread = std::thread::spawn(move || {
        let until = Instant::now() + Duration::from_secs(4);
        while !path.exists() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        stop.store(true, Ordering::Release);
    });
    let result = manager
        .execute_owned(
            &owner,
            commands::shell_name(),
            &fixture.args(true),
            &fixture.workspace(),
            &fixture.root.join("private"),
            true,
            &cancel,
        )
        .await
        .unwrap();
    thread.join().unwrap();
    let ready = fixture.ready();
    assert_eq!(result["cancelled"], true);
    assert!(!running(ready["pid"].as_u64().unwrap() as u32));
    assert!(
        owner
            .ports(
                &AtomicBool::new(false),
                Instant::now() + Duration::from_secs(1)
            )
            .unwrap()
            .is_empty()
    );
    manager.shutdown().await;
}
