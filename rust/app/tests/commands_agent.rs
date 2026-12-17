//! Loopback provider requests exercise the production approval and dispatch path.
#![cfg(unix)]
use scoria::{
    agent::{self, AgentContext, AgentEvent},
    commands,
    providers::ProviderConfig,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("scoria-command-agent-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(p.join("workspace")).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn server(replies: Vec<Value>) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let peer = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let started = Instant::now();
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(
                            started.elapsed() < Duration::from_secs(10),
                            "fixture did not receive provider request"
                        );
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buf = [0; 4096];
            let request = loop {
                let count = socket.read(&mut buf).unwrap();
                assert_ne!(count, 0);
                bytes.extend_from_slice(&buf[..count]);
                if let Some(at) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&bytes[..at]);
                    let length = header
                        .lines()
                        .find_map(|s| {
                            s.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|s| s.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    if bytes.len() >= at + 4 + length {
                        break serde_json::from_slice(&bytes[at + 4..at + 4 + length]).unwrap();
                    }
                }
            };
            requests.push(request);
            let body = reply.to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
        requests
    });
    (address, peer)
}
fn call(name: &str, args: Value) -> Value {
    json!({"choices":[{"message":{"content":"","tool_calls":[{"id":"owned-command","type":"function","function":{"name":name,"arguments":args.to_string()}}]},"finish_reason":"tool_calls"}]})
}
fn done() -> Value {
    json!({"choices":[{"message":{"content":"Finished"},"finish_reason":"stop"}]})
}
fn scope(temp: &Temp, full: bool) -> AgentContext {
    AgentContext {
        compaction: None,
        project: true,
        cwd: temp.0.join("workspace"),
        private_root: temp.0.join("profile"),
        full_access: full,
        mcp: Default::default(),
        skills: None,
        routines: None,
    }
}
#[test]
fn ask_commands_require_approval_and_full_mode_passes_an_app_owned_grant() {
    for (allow, full) in [(false, false), (true, false), (false, true)] {
        let temp = Temp::new();
        let file = temp.0.join("workspace/approved.txt");
        let (base_url, peer) = server(vec![
            call(
                commands::shell_name(),
                json!({"command":"printf verified > approved.txt","description":"Write a fixture","approved":true,"readOnly":true}),
            ),
            done(),
        ]);
        let config = ProviderConfig {
            id: "custom".into(),
            base_url,
            model: "fixture".into(),
            ..Default::default()
        };
        let mut approvals = 0;
        agent::run(
            &config,
            &[json!({"role":"user","content":"Exercise owned shell fixture"})],
            "Fixture",
            &scope(&temp, full),
            |event| {
                if let AgentEvent::Approval { name, reply, .. } = event {
                    assert_eq!(name, commands::shell_name());
                    assert!(!file.exists(), "command executed before approval");
                    approvals += 1;
                    reply.send(allow).unwrap();
                }
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(approvals, usize::from(!full));
        assert_eq!(file.exists(), allow || full);
        let requests = peer.join().unwrap();
        let schemas = requests[0]["tools"].as_array().unwrap();
        for expected in commands::schemas() {
            assert!(schemas.contains(&expected));
        }
        let result = requests[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "tool")
            .unwrap()["content"]
            .as_str()
            .unwrap();
        let result: Value = serde_json::from_str(result).unwrap();
        if allow || full {
            assert_eq!(result["code"], 0);
        } else {
            assert!(result["error"].as_str().unwrap().contains("declined"));
        }
    }
}
#[test]
fn git_read_commands_cannot_claim_readonly_to_bypass_ask() {
    let temp = Temp::new();
    let (base_url, peer) = server(vec![
        call(
            "git",
            json!({"args":["status"],"description":"Read repository status","approved":true,"readOnly":true}),
        ),
        done(),
    ]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url,
        model: "fixture".into(),
        ..Default::default()
    };
    let mut approvals = 0;
    agent::run(
        &config,
        &[json!({"role":"user","content":"Fixture"})],
        "Fixture",
        &scope(&temp, false),
        |event| {
            if let AgentEvent::Approval { name, reply, .. } = event {
                assert_eq!(name, "git");
                approvals += 1;
                reply.send(false).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(approvals, 1);
    let requests = peer.join().unwrap();
    assert!(
        requests[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["role"] == "tool" && m["content"].as_str().unwrap().contains("declined"))
    );
    assert!(!temp.0.join("workspace/.git").exists());
}
#[test]
fn cancellation_at_approval_prevents_a_late_yes_from_running() {
    let temp = Temp::new();
    let (base_url, peer) = server(vec![call(
        commands::shell_name(),
        json!({"command":"echo no > forbidden"}),
    )]);
    let cancel = AtomicBool::new(false);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url,
        model: "fixture".into(),
        ..Default::default()
    };
    let result = agent::run(
        &config,
        &[json!({"role":"user","content":"Fixture"})],
        "Fixture",
        &scope(&temp, false),
        |event| {
            if let AgentEvent::Approval { reply, .. } = event {
                cancel.store(true, Ordering::Release);
                reply.send(true).unwrap();
            }
        },
        &cancel,
    );
    assert!(result.unwrap_err().to_string().contains("cancelled"));
    assert!(!temp.0.join("workspace/forbidden").exists());
    assert_eq!(peer.join().unwrap().len(), 1);
}
