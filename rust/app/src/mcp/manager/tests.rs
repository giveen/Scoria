use super::*;
use std::{
    fs,
    io::Write,
    process::{Command as ProcessCommand, Stdio},
    time::Instant,
};
struct Fixture {
    root: PathBuf,
    store: Store,
}
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-mcp-manager-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("home")).unwrap();
        let store = Store::new(root.join("profile"));
        Self { root, store }
    }
    fn config(&self, id: &str) -> McpConfig {
        let script = self.root.join("owned-mcp");
        if !script.exists() {
            fs::copy(
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/mcp_manager_server.py"
                ),
                &script,
            )
            .unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let mut config = McpConfig {
            id: id.into(),
            name: format!("Server {id}"),
            trusted: true,
            cwd: self.root.to_string_lossy().into_owned(),
            ..Default::default()
        };
        #[cfg(unix)]
        {
            config.command = script.to_string_lossy().into_owned();
        }
        #[cfg(windows)]
        {
            config.command = "python3".into();
            config.args = vec![script.to_string_lossy().into_owned()];
        }
        for key in ["HOME", "USERPROFILE", "APPDATA", "LOCALAPPDATA"] {
            config.env.insert(
                key.into(),
                self.root.join("home").to_string_lossy().into_owned(),
            );
        }
        config.env.insert(
            "SCORIA_MCP_MANAGER_LOG".into(),
            self.root.join("events").to_string_lossy().into_owned(),
        );
        config.env.insert("SCORIA_MCP_MANAGER_ID".into(), id.into());
        config
    }
    fn manager(&self, configs: Vec<McpConfig>) -> Manager {
        self.store.write("native-mcp", &json!(configs)).unwrap();
        Manager::for_profile(self.store.clone(), configs, vec![self.root.clone()]).unwrap()
    }
    fn events(&self) -> Vec<Value> {
        fs::read_to_string(self.root.join("events"))
            .unwrap_or_default()
            .lines()
            .filter_map(|s| serde_json::from_str(s).ok())
            .collect()
    }
    fn wait(&self, manager: &Manager, test: impl Fn(&Snapshot) -> bool) -> Arc<Snapshot> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            if let Some(snapshot) = manager.try_snapshot()
                && test(&snapshot)
            {
                return snapshot;
            }
            assert!(Instant::now() < deadline, "MCP manager condition timed out");
            thread::sleep(Duration::from_millis(10));
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn oracle(cases: Value) -> Value {
    let env = super::super::default_environment_for(
        if cfg!(windows) { "win32" } else { "posix" },
        std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
    );
    let mut child = ProcessCommand::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/mcp_manager.cjs"
        ))
        .env_clear()
        .envs(env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn sdk_safe_environment_matches_actual_source_without_secret_inheritance() {
    let environment = json!({"HOME":"owned-home","USER":"owned-user","LOGNAME":"owned-log","PATH":"owned-path","SHELL":"() { fixture; }","TERM":"xterm","APPDATA":"owned-app","HOMEDRIVE":"C:","HOMEPATH":"owned-homepath","LOCALAPPDATA":"owned-local","PROCESSOR_ARCHITECTURE":"AMD64","SYSTEMDRIVE":"C:","SYSTEMROOT":"owned-system","TEMP":"owned-temp","USERNAME":"owned-user","USERPROFILE":"owned-profile","PROGRAMFILES":"owned-programs","VENDOR_API_KEY":"fixture-secret-not-inherited","NODE_OPTIONS":"fixture-not-inherited"});
    let cases = json!([{"kind":"environment","platform":"linux","environment":environment},{"kind":"environment","platform":"win32","environment":environment}]);
    let expected = oracle(cases);
    for (k, platform) in ["linux", "win32"].iter().enumerate() {
        let got = super::super::default_environment_for(
            platform,
            environment
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().into())),
        );
        assert_eq!(json!(got), expected[k]);
        assert!(!got.contains_key("VENDOR_API_KEY"));
        assert!(!got.contains_key("NODE_OPTIONS"));
    }
}
#[test]
fn source_snapshot_preserves_server_order_collision_suffixes_and_disabled_tools() {
    let fixture = Fixture::new();
    let mut a = fixture.config("z-last");
    a.name = "Same server".into();
    let mut b = fixture.config("a-first");
    b.name = a.name.clone();
    b.disabled_tools = vec!["hidden".into()];
    let rows = json!({"z-last":{"status":"connected","tools":[{"name":"echo","title":"","annotations":{"title":"Echo"}},{"name":"echo!","description":null}],"resources":[{"uri":"fixture://a","name":"A"}],"prompts":[{"name":"hello"}]},"a-first":{"status":"connected","tools":[{"name":"echo","inputSchema":{"type":"object"}},{"name":"hidden"}]}});
    let configs = vec![a, b];
    let expected = oracle(json!([{"kind":"snapshot","configs":configs,"runtimes":rows}]));
    let mut runtime = BTreeMap::new();
    for (id, value) in rows.as_object().unwrap() {
        let mut row = Row::default();
        for (k, v) in value.as_object().unwrap() {
            row.runtime[k] = v.clone();
        }
        runtime.insert(id.clone(), row);
    }
    let mut got = Snapshot::build(&configs, &runtime, String::new()).value;
    for server in got["servers"].as_array_mut().unwrap() {
        server.as_object_mut().unwrap().remove("trusted");
    }
    assert_eq!(got, expected[0]);
    assert_eq!(got["servers"][0]["id"], "z-last");
    assert_eq!(got["tools"][2]["fullName"], "mcp__Same_server__echo_3");
}
#[test]
fn shared_startup_launches_only_existing_enabled_trusted_servers_once() {
    let fixture = Fixture::new();
    let active = fixture.config("active");
    let mut untrusted = fixture.config("untrusted");
    untrusted.trusted = false;
    let mut disabled = fixture.config("disabled");
    disabled.enabled = false;
    let configs = vec![untrusted, active, disabled];
    let manager = fixture.manager(configs.clone());
    let peer =
        Manager::for_profile(fixture.store.clone(), configs, vec![fixture.root.clone()]).unwrap();
    assert!(manager.same_service(&peer));
    manager.startup().unwrap();
    peer.startup().unwrap();
    let snapshot = fixture.wait(&manager, |s| s.clients.len() == 1);
    assert!(snapshot.clients.contains_key("active"));
    assert_eq!(snapshot.value["servers"][0]["id"], "untrusted");
    assert_eq!(snapshot.value["tools"].as_array().unwrap().len(), 2);
    assert_eq!(
        fixture
            .events()
            .iter()
            .filter(|e| e["started"] == true)
            .count(),
        1
    );
    manager.shutdown();
    assert!(snapshot.clients["active"].is_closed());
}
#[test]
fn metadata_does_not_reconnect_and_disconnect_revokes_old_client_before_teardown() {
    let fixture = Fixture::new();
    let config = fixture.config("one");
    let manager = fixture.manager(vec![config.clone()]);
    manager.startup().unwrap();
    let snapshot = fixture.wait(&manager, |s| s.clients.contains_key("one"));
    let client = snapshot.clients["one"].clone();
    let mut renamed = config;
    renamed.name = "Renamed".into();
    renamed.disabled_tools = vec!["blocked".into()];
    manager.save_approved(renamed).unwrap();
    let current = fixture.wait(&manager, |s| {
        s.configs[0].name == "Renamed" && s.value["tools"].as_array().is_some_and(|t| t.len() == 1)
    });
    assert!(Arc::ptr_eq(&client, &current.clients["one"]));
    assert_eq!(
        fixture
            .events()
            .iter()
            .filter(|e| e["started"] == true)
            .count(),
        1
    );
    assert!(
        client
            .call_tool("blocked", json!({}), &AtomicBool::new(false))
            .is_err()
    );
    let before = fixture
        .events()
        .iter()
        .filter(|e| e["method"] == "tools/call")
        .count();
    manager.disconnect("one").unwrap();
    assert!(
        client
            .call_tool("echo", json!({}), &AtomicBool::new(false))
            .is_err()
    );
    fixture.wait(&manager, |s| {
        s.value["servers"][0]["status"] == "disconnected"
    });
    assert_eq!(
        before,
        fixture
            .events()
            .iter()
            .filter(|e| e["method"] == "tools/call")
            .count()
    );
    assert_eq!(
        fixture.store.read("native-mcp").unwrap().unwrap()[0]["enabled"],
        true
    );
    manager.shutdown();
}
#[test]
fn settings_switches_preserve_trust_and_identity_and_update_tool_admission() {
    let fixture = Fixture::new();
    let approved = fixture.config("approved");
    let mut untrusted = fixture.config("untrusted");
    untrusted.trusted = false;
    let manager = fixture.manager(vec![approved.clone(), untrusted]);
    manager.startup().unwrap();
    let snapshot = fixture.wait(&manager, |s| s.clients.contains_key("approved"));
    let client = snapshot.clients["approved"].clone();
    manager.set_enabled("untrusted", true).unwrap();
    manager.set_tool_enabled("approved", "echo", false).unwrap();
    fixture.wait(&manager, |s| {
        s.configs[0].disabled_tools.contains(&"echo".into())
            && s.value["tools"].as_array().unwrap().len() == 1
    });
    assert!(
        client
            .call_tool("echo", json!({}), &AtomicBool::new(false))
            .is_err()
    );
    manager.set_tool_enabled("approved", "echo", true).unwrap();
    fixture.wait(&manager, |s| {
        s.configs[0].disabled_tools.is_empty() && s.value["tools"].as_array().unwrap().len() == 2
    });
    assert!(
        client
            .call_tool("echo", json!({}), &AtomicBool::new(false))
            .is_ok()
    );
    manager.set_enabled("approved", false).unwrap();
    assert!(client.is_closed());
    fixture.wait(&manager, |s| {
        !s.configs[0].enabled && s.value["servers"][0]["status"] == "disconnected"
    });
    manager.set_enabled("approved", true).unwrap();
    let snapshot = fixture.wait(&manager, |s| s.clients.contains_key("approved"));
    assert!(!Arc::ptr_eq(&client, &snapshot.clients["approved"]));
    assert!(!snapshot.configs[1].trusted);
    assert_eq!(snapshot.configs[0].command, approved.command);
    assert_eq!(snapshot.configs[0].env, approved.env);
    assert!(
        fixture
            .events()
            .iter()
            .all(|event| event["server"] != "untrusted")
    );
    manager.shutdown();
}
#[test]
fn stale_connect_generation_is_cancelled_before_replacement_and_remove_stays_removed() {
    let fixture = Fixture::new();
    let mut config = fixture.config("one");
    config
        .env
        .insert("SCORIA_MCP_MANAGER_DELAY".into(), "2".into());
    let manager = fixture.manager(vec![config.clone()]);
    manager.startup().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while fixture.events().is_empty() {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    config
        .env
        .insert("SCORIA_MCP_MANAGER_DELAY".into(), "0".into());
    config
        .env
        .insert("SCORIA_MCP_MANAGER_VERSION".into(), "new".into());
    manager.save_approved(config).unwrap();
    fixture.wait(&manager, |s| {
        s.clients.contains_key("one") && s.value["servers"][0]["serverInfo"]["version"] == "new"
    });
    let starts = fixture
        .events()
        .into_iter()
        .filter(|e| e["started"] == true)
        .collect::<Vec<_>>();
    assert_eq!(starts.len(), 2);
    assert!(
        starts
            .iter()
            .all(|e| e["overlap"].as_array().unwrap().is_empty())
    );
    manager.remove("one").unwrap();
    fixture.wait(&manager, |s| s.configs.is_empty() && s.clients.is_empty());
    assert_eq!(
        fixture.store.read("native-mcp").unwrap().unwrap(),
        json!([])
    );
    manager.shutdown();
}
#[test]
fn stderr_without_newline_is_bounded_and_does_not_hide_catalogue_notifications() {
    let fixture = Fixture::new();
    let mut config = fixture.config("flood");
    config.env.insert(
        "SCORIA_MCP_MANAGER_STDERR".into(),
        (16 * 1024 * 1024).to_string(),
    );
    let manager = fixture.manager(vec![config]);
    manager.startup().unwrap();
    let snapshot = fixture.wait(&manager, |s| s.clients.contains_key("flood"));
    let client = snapshot.clients["flood"].clone();
    let before = client.catalogue_revisions();
    client
        .call_tool("notify", json!({}), &AtomicBool::new(false))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while client.catalogue_revisions() == before {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(5));
    }
    let snapshot = fixture.wait(&manager, |s| {
        s.value["servers"][0]["stderr"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    });
    let lines = snapshot.value["servers"][0]["stderr"].as_array().unwrap();
    assert!(lines.len() <= 24);
    assert!(
        lines
            .iter()
            .all(|line| line.as_str().unwrap().chars().count() <= 4096)
    );
    manager.shutdown();
}
#[test]
fn import_remains_inert_until_deliberate_approval_and_profile_reopen_never_overlaps() {
    let fixture = Fixture::new();
    let config = fixture.config("imported");
    let manager = fixture.manager(vec![]);
    manager.startup().unwrap();
    manager.import(vec![config.clone()]).unwrap();
    fixture.wait(&manager, |s| s.configs.len() == 1);
    assert!(fixture.events().is_empty());
    assert!(
        !fixture.store.read("native-mcp").unwrap().unwrap()[0]["trusted"]
            .as_bool()
            .unwrap()
    );
    manager.approve_connect("imported").unwrap();
    let snapshot = fixture.wait(&manager, |s| s.clients.contains_key("imported"));
    let stale = snapshot.clients["imported"].clone();
    drop(snapshot);
    drop(manager);
    assert!(stale.is_closed());
    let replacement = Manager::for_profile(
        fixture.store.clone(),
        vec![config],
        vec![fixture.root.clone()],
    )
    .unwrap();
    replacement.startup().unwrap();
    fixture.wait(&replacement, |s| s.clients.contains_key("imported"));
    let starts = fixture
        .events()
        .into_iter()
        .filter(|e| e["started"] == true)
        .collect::<Vec<_>>();
    assert_eq!(starts.len(), 2);
    assert!(
        starts
            .iter()
            .all(|event| event["overlap"].as_array().unwrap().is_empty())
    );
    replacement.shutdown();
}
#[test]
fn source_reconnect_predicate_matches_actual_manager_updates() {
    let fixture = Fixture::new();
    let config = fixture.config("one");
    let original = serde_json::to_value(&config).unwrap();
    let changes = vec![
        json!({"name":"Rename"}),
        json!({"disabledTools":["echo"]}),
        json!({"source":"changed"}),
        json!({"command":"different-owned-command"}),
        json!({"args":["--flag"]}),
        json!({"env":{"HOME":"owned"}}),
        json!({"headers":{"X-Fixture":"owned"}}),
        json!({"cwd":"owned-cwd"}),
        json!({"url":"http://127.0.0.1:1/mcp"}),
        json!({"transport":"sse"}),
        json!({"enabled":false}),
    ];
    let expected=oracle(json!(changes.iter().map(|changes|json!({"kind":"update","configs":[original],"id":"one","connected":true,"changes":changes})).collect::<Vec<_>>()));
    for (k, changes) in changes.iter().enumerate() {
        let mut next = original.clone();
        for (key, value) in changes.as_object().unwrap() {
            next[key] = value.clone();
        }
        let next: McpConfig = serde_json::from_value(next).unwrap();
        let reconnect = next.enabled && changed_connection(&config, &next);
        assert_eq!(
            reconnect,
            expected[k]["calls"]
                .as_array()
                .unwrap()
                .iter()
                .any(|call| call[0] == "connect"),
            "{changes}"
        );
    }
}
#[test]
fn app_shutdown_revokes_admission_and_joins_only_owned_profile_workers() {
    const FLAG: &str = "SCORIA_MCP_MANAGER_SHUTDOWN_TEST";
    if std::env::var(FLAG).as_deref() != Ok("1") {
        let output=ProcessCommand::new(std::env::current_exe().unwrap()).args(["--exact","mcp::manager::tests::app_shutdown_revokes_admission_and_joins_only_owned_profile_workers","--nocapture"]).env(FLAG,"1").output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let a = Fixture::new();
    let b = Fixture::new();
    let left = a.manager(vec![a.config("left")]);
    let right = b.manager(vec![b.config("right")]);
    left.startup().unwrap();
    right.startup().unwrap();
    let old = a.wait(&left, |s| s.clients.contains_key("left")).clients["left"].clone();
    b.wait(&right, |s| s.clients.contains_key("right"));
    let shutdown = prepare_shutdown();
    assert!(old.is_closed());
    assert!(
        old.call_tool("echo", json!({}), &AtomicBool::new(false))
            .is_err()
    );
    assert!(left.approve_connect("left").is_err());
    let third = Fixture::new();
    assert!(Manager::for_profile(third.store.clone(), vec![], vec![]).is_err());
    shutdown.finish();
    assert!(old.runtime().is_err());
    #[cfg(unix)]
    for event in a
        .events()
        .into_iter()
        .chain(b.events())
        .filter(|e| e["started"] == true)
    {
        let pid = event["pid"].as_i64().unwrap() as i32;
        assert_eq!(
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None),
            Err(nix::errno::Errno::ESRCH)
        );
    }
}
#[test]
fn worker_unwind_cancels_and_reaps_owned_connections_without_leaking_a_global_worker() {
    let fixture = Fixture::new();
    let manager = fixture.manager(vec![fixture.config("unwind")]);
    manager.startup().unwrap();
    let old = fixture
        .wait(&manager, |s| s.clients.contains_key("unwind"))
        .clients["unwind"]
        .clone();
    manager.send(Command::Panic).unwrap();
    fixture.wait(&manager, |s| {
        s.operation_error == "MCP service worker stopped unexpectedly"
    });
    assert!(old.is_closed());
    assert!(old.runtime().is_err());
    manager.shutdown();
    #[cfg(unix)]
    for event in fixture
        .events()
        .into_iter()
        .filter(|e| e["started"] == true)
    {
        assert_eq!(
            nix::sys::signal::kill(
                nix::unistd::Pid::from_raw(event["pid"].as_i64().unwrap() as i32),
                None
            ),
            Err(nix::errno::Errno::ESRCH)
        );
    }
}
