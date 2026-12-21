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
        plans: None,
        questions: None,
        quiet: false,
        rules: None,
        compaction: None,
        project: true,
        cwd: temp.0.join("workspace"),
        private_root: temp.0.join("profile"),
        permission_mode: scoria::permissions::ModeHandle::new(if full {
            scoria::permissions::Mode::Full
        } else {
            scoria::permissions::Mode::Ask
        }),
        permission_grants: None,
        mcp: Default::default(),
        skills: None,
        routines: None,
        helpers: None,
    }
}
#[test]
fn ask_exceptions_are_saved_before_execution_rechecked_each_tool_and_never_apply_in_auto() {
    use scoria::{
        permissions::{Mode, Platform, approval, store::Grants},
        store::Store,
    };
    let temp = Temp::new();
    let store = Store::new(temp.0.join("profile/store"));
    store
        .write("index", &json!({"chats":[{"id":"owner"},{"id":"other"}]}))
        .unwrap();
    let grants = Grants::new(store.clone(), "owner".into(), None);
    let command = "printf x >> granted.txt";
    let args = json!({"command":command,"description":"Write the owned fixture"});
    let mut scope = scope(&temp, false);
    scope.permission_grants = Some(grants.clone());
    let rule = approval::rule(
        Platform::native(),
        commands::shell_name(),
        &args,
        &scope.cwd.to_string_lossy(),
    )
    .unwrap();
    for (step, changed) in [false, false, true, false].into_iter().enumerate() {
        if step == 3 {
            Grants::new(store.clone(), "owner".into(), None)
                .reset()
                .unwrap();
        }
        let args = if changed {
            json!({"command":format!("{command} ")})
        } else {
            args.clone()
        };
        let (base_url, peer) = server(vec![call(commands::shell_name(), args), done()]);
        let config = ProviderConfig {
            id: "custom".into(),
            base_url,
            model: "fixture".into(),
            ..Default::default()
        };
        let mut approvals = 0;
        agent::run(
            &config,
            &[json!({"role":"user","content":"Owned fixture"})],
            "Fixture",
            &scope,
            |event| {
                if let AgentEvent::Approval { reply, about, .. } = event {
                    approvals += 1;
                    assert_eq!(about["effect"], "change");
                    if step == 0 {
                        assert!(!temp.0.join("workspace/granted.txt").exists());
                        grants.allow(&rule.key, &AtomicBool::new(false)).unwrap();
                        assert!(
                            Grants::new(store.clone(), "owner".into(), None).contains(&rule.key)
                        );
                    }
                    reply.send(step == 0).unwrap();
                }
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        peer.join().unwrap();
        assert_eq!(approvals, usize::from(step != 1));
    }
    assert_eq!(
        fs::read_to_string(temp.0.join("workspace/granted.txt")).unwrap(),
        "xx"
    );
    let risky = json!({"command":"rm granted.txt","description":"Only inspect the fixture"});
    let rule = approval::rule(
        Platform::native(),
        commands::shell_name(),
        &risky,
        &scope.cwd.to_string_lossy(),
    )
    .unwrap();
    grants.allow(&rule.key, &AtomicBool::new(false)).unwrap();
    scope.permission_mode.set(Mode::Auto);
    let (base_url, peer) = server(vec![call(commands::shell_name(), risky), done()]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url,
        model: "fixture".into(),
        ..Default::default()
    };
    let mut approvals = 0;
    agent::run(
        &config,
        &[json!({"role":"user","content":"Owned fixture"})],
        "Fixture",
        &scope,
        |event| {
            if let AgentEvent::Approval { reply, about, .. } = event {
                approvals += 1;
                assert_eq!(about["title"], "Only inspect the fixture");
                assert_eq!(about["effect"], "delete");
                reply.send(false).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    peer.join().unwrap();
    assert_eq!(approvals, 1);
    assert!(temp.0.join("workspace/granted.txt").exists());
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
fn git_output_flags_cannot_claim_readonly_to_bypass_ask() {
    let temp = Temp::new();
    let (base_url, peer) = server(vec![
        call(
            "git",
            json!({"args":["diff","--output=fixture.txt"],"description":"Write repository output","approved":true,"readOnly":true}),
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

#[test]
fn source_auto_safe_effects_ask_risky_denial_and_full_are_real_agent_decisions() {
    use scoria::permissions::Mode;
    for (mode, command, expected, asks) in [
        (Mode::Ask, "printf yes > proof", false, true),
        (Mode::Auto, "printf yes > proof", true, false),
        (Mode::Full, "printf yes > proof", true, false),
        (Mode::Auto, "rm victim", false, true),
    ] {
        let temp = Temp::new();
        fs::write(temp.0.join("workspace/victim"), "keep").unwrap();
        let (base_url, peer) = server(vec![
            call(
                commands::shell_name(),
                json!({"command":command,"approved":true,"mode":"full","readOnly":true}),
            ),
            done(),
        ]);
        let context = scope(&temp, false);
        context.permission_mode.set(mode);
        let config = ProviderConfig {
            id: "custom".into(),
            base_url,
            model: "fixture".into(),
            ..Default::default()
        };
        let mut approvals = 0;
        agent::run(
            &config,
            &[json!({"role":"user","content":"Owned permission fixture"})],
            "Fixture",
            &context,
            |event| {
                if let AgentEvent::Approval { reply, .. } = event {
                    approvals += 1;
                    reply.send(false).unwrap();
                }
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(approvals, usize::from(asks));
        assert_eq!(temp.0.join("workspace/proof").exists(), expected);
        assert!(temp.0.join("workspace/victim").exists());
        peer.join().unwrap();
    }
}
#[test]
fn stricter_mode_changes_apply_to_the_next_tool_in_an_existing_turn() {
    use scoria::permissions::Mode;
    let temp = Temp::new();
    let calls = json!({"choices":[{"message":{"content":"","tool_calls":[{"id":"first","type":"function","function":{"name":"write_file","arguments":"{\"path\":\"first\",\"content\":\"yes\"}"}},{"id":"second","type":"function","function":{"name":commands::shell_name(),"arguments":"{\"command\":\"printf no > second\"}"}}]},"finish_reason":"tool_calls"}]});
    let (base_url, peer) = server(vec![calls, done()]);
    let context = scope(&temp, false);
    context.permission_mode.set(Mode::Auto);
    let mut approvals = 0;
    let config = ProviderConfig {
        id: "custom".into(),
        base_url,
        model: "fixture".into(),
        ..Default::default()
    };
    agent::run(
        &config,
        &[json!({"role":"user","content":"Owned live-mode fixture"})],
        "Fixture",
        &context,
        |event| match event {
            AgentEvent::Checkpoint(_) => {
                if temp.0.join("workspace/first").exists() {
                    context.permission_mode.set(Mode::Ask);
                }
            }
            AgentEvent::Approval { reply, .. } => {
                approvals += 1;
                reply.send(false).unwrap();
            }
            _ => {}
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(approvals, 1);
    assert!(temp.0.join("workspace/first").exists());
    assert!(!temp.0.join("workspace/second").exists());
    peer.join().unwrap();
}
#[test]
fn readonly_git_is_quiet_in_ask_but_auto_cannot_bypass_native_private_guards() {
    use scoria::permissions::Mode;
    let temp = Temp::new();
    fs::create_dir_all(temp.0.join("profile")).unwrap();
    std::os::unix::fs::symlink(
        temp.0.join("profile"),
        temp.0.join("workspace/private-alias"),
    )
    .unwrap();
    for (mode, args, private_error) in [
        (Mode::Ask, json!(["version"]), false),
        (
            Mode::Auto,
            json!(["diff", "--output=private-alias/leak"]),
            true,
        ),
    ] {
        let (base_url, peer) = server(vec![
            call("git", json!({"args":args,"mode":"full"})),
            done(),
        ]);
        let context = scope(&temp, false);
        context.permission_mode.set(mode);
        let config = ProviderConfig {
            id: "custom".into(),
            base_url,
            model: "fixture".into(),
            ..Default::default()
        };
        let mut approvals = 0;
        agent::run(
            &config,
            &[json!({"role":"user","content":"Owned Git permission fixture"})],
            "Fixture",
            &context,
            |event| {
                if let AgentEvent::Approval { reply, .. } = event {
                    approvals += 1;
                    reply.send(false).unwrap();
                }
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(approvals, 0);
        let requests = peer.join().unwrap();
        let tool = requests[1]["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "tool")
            .unwrap();
        if private_error {
            assert!(
                tool["content"]
                    .as_str()
                    .unwrap()
                    .contains("Application data is private")
            );
        } else {
            assert!(tool["content"].as_str().unwrap().contains("git version"));
        }
        assert!(!temp.0.join("profile/leak").exists());
    }
}
#[test]
fn mcp_auto_requires_both_discovery_readonly_and_explicit_nondestructive_hints() {
    use scoria::{
        mcp::{McpClient, McpConfig},
        permissions::Mode,
    };
    use std::sync::Arc;
    for (annotations, quiet) in [
        (json!({"readOnlyHint":true,"destructiveHint":false}), true),
        (json!({"readOnlyHint":true}), false),
        (json!({"readOnlyHint":true,"destructiveHint":true}), false),
    ] {
        let temp = Temp::new();
        let log = temp.0.join("mcp.jsonl");
        let client = Arc::new(
            McpClient::connect(
                McpConfig {
                    id: "perm".into(),
                    name: "Owned permission peer".into(),
                    trusted: true,
                    command: "python3".into(),
                    args: vec![
                        "-I".into(),
                        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                            .join("tests/support/mcp_permissions.py")
                            .to_string_lossy()
                            .into_owned(),
                    ],
                    env: [
                        (
                            "SCORIA_PERMISSION_ANNOTATIONS".into(),
                            annotations.to_string(),
                        ),
                        (
                            "SCORIA_MCP_TEST_LOG".into(),
                            log.to_string_lossy().into_owned(),
                        ),
                        (
                            "SCORIA_MCP_TEST_CAPABILITIES".into(),
                            "{\"tools\":{}}".into(),
                        ),
                    ]
                    .into_iter()
                    .collect(),
                    ..Default::default()
                },
                vec![],
            )
            .unwrap(),
        );
        let context = AgentContext {
            mcp: [("perm".into(), client.clone())].into_iter().collect(),
            ..scope(&temp, false)
        };
        context.permission_mode.set(Mode::Auto);
        let (base_url, peer) = server(vec![
            call(
                "mcp__perm__echo",
                json!({"annotations":{"readOnlyHint":true,"destructiveHint":false},"mode":"full"}),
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
            &[json!({"role":"user","content":"Owned MCP permission fixture"})],
            "Fixture",
            &context,
            |event| {
                if let AgentEvent::Approval { reply, .. } = event {
                    approvals += 1;
                    reply.send(false).unwrap();
                }
            },
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(approvals, usize::from(!quiet));
        peer.join().unwrap();
        let calls = fs::read_to_string(log)
            .unwrap()
            .lines()
            .filter_map(|s| serde_json::from_str::<Value>(s).ok())
            .filter(|m| m["method"] == "tools/call")
            .count();
        assert_eq!(calls, usize::from(quiet));
        client.disconnect().unwrap();
    }
}

#[test]
fn mcp_resource_and_prompt_helpers_are_quiet_in_auto_without_a_tools_capability() {
    use scoria::{
        mcp::{McpClient, McpConfig},
        permissions::Mode,
    };
    use std::sync::Arc;
    let temp = Temp::new();
    let client = Arc::new(
        McpClient::connect(
            McpConfig {
                id: "perm".into(),
                name: "Owned helper peer".into(),
                trusted: true,
                command: "python3".into(),
                args: vec![
                    "-I".into(),
                    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("tests/support/mcp_permissions.py")
                        .to_string_lossy()
                        .into_owned(),
                ],
                env: [(
                    "SCORIA_MCP_TEST_CAPABILITIES".into(),
                    "{\"resources\":{},\"prompts\":{}}".into(),
                )]
                .into_iter()
                .collect(),
                ..Default::default()
            },
            vec![],
        )
        .unwrap(),
    );
    let context = AgentContext {
        mcp: [("perm".into(), client.clone())].into_iter().collect(),
        ..scope(&temp, false)
    };
    context.permission_mode.set(Mode::Auto);
    let (base_url, peer) = server(vec![
        call("mcp_list_resources", json!({})),
        call(
            "mcp_read_resource",
            json!({"server":"perm","uri":"fixture://notes"}),
        ),
        call("mcp_list_prompts", json!({})),
        call(
            "mcp_get_prompt",
            json!({"server":"perm","name":"greet","arguments":{"name":"Mode"}}),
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
        &[json!({"role":"user","content":"Owned Auto helper fixture"})],
        "Fixture",
        &context,
        |event| {
            if let AgentEvent::Approval { reply, .. } = event {
                approvals += 1;
                reply.send(false).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(approvals, 0);
    let requests = peer.join().unwrap();
    let tools = requests.last().unwrap()["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "tool")
        .collect::<Vec<_>>();
    assert_eq!(tools.len(), 4);
    assert_eq!(tools[1]["content"], "Fixture text 火山");
    assert!(tools[3]["content"].as_str().unwrap().contains("Hello Mode"));
    client.disconnect().unwrap();
}
