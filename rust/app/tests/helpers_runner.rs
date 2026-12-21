use scoria::{
    crypto::Sealed,
    helpers::{
        runner::{self, Setup},
        runtime::Runtime,
        store as helper_store,
    },
    permissions::ModeHandle,
    providers::{CompletionOptions, ProviderConfig},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
    thread,
    time::{Duration, Instant},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-helpers-runner-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("workspace")).unwrap();
        fs::create_dir_all(path.join("profile")).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn server(reply: Value, requests: usize) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..requests {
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
            seen.push(serde_json::from_slice::<Value>(&bytes[split.0..split.0 + split.1]).unwrap());
            let body = reply.to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        }
        seen
    });
    (address, handle)
}

fn until(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if check() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("condition did not settle");
}

fn setup(fixture: &Fixture, address: String) -> Setup {
    Setup {
        chat: "chat-1".into(),
        config: ProviderConfig {
            id: "custom".into(),
            model: "fixture".into(),
            base_url: address,
            ..Default::default()
        },
        system: "You are a helper.".into(),
        cwd: fixture.0.join("workspace"),
        private_root: fixture.0.join("profile"),
        project: false,
        permission_mode: ModeHandle::default(),
        permission_grants: None,
        mcp: Default::default(),
        skills: None,
        completion: CompletionOptions::default(),
    }
}

#[test]
fn real_runner_runs_helper_turn_without_helper_tools() {
    let fixture = Fixture::new();
    let reply = json!({
        "choices": [{"message": {"role": "assistant", "content": "Helper done"}, "finish_reason": "stop"}],
        "usage": {"total_tokens": 3}
    });
    let (address, server) = server(reply, 1);
    let runtime = Runtime::new(runner::unconfigured(), Arc::new(|| 10_000));
    let handle = runtime.conversation("chat-1", &[]).unwrap();
    runtime
        .set_runner(&handle, runner::runner(setup(&fixture, address)))
        .unwrap();
    let cancel = AtomicBool::new(false);
    runtime
        .execute_blocking(
            &handle,
            "spawn_agent",
            &json!({"task_name": "Inspect", "message": "Inspect the folder"}),
            &cancel,
        )
        .unwrap();
    until(|| {
        runtime
            .stored(&handle)
            .unwrap()
            .first()
            .is_some_and(|helper| helper["state"] == "done")
    });
    let stored = runtime.stored(&handle).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0]["state"], "done");
    assert_eq!(stored[0]["final"], "Helper done");
    assert!(
        stored[0]["messages"]
            .as_array()
            .is_some_and(|messages| !messages.is_empty())
    );
    let requests = server.join().unwrap();
    let request = requests[0].to_string();
    assert!(!request.contains("spawn_agent"));
    assert!(!request.contains("wait_agent"));
    assert!(!request.contains("# Helpers"));
    runtime.shutdown_blocking().unwrap();
}

#[test]
fn helper_store_round_trips_and_restores_conversation() {
    let fixture = Fixture::new();
    let store = Store::new(fixture.0.join("store"));
    assert!(helper_store::load(&store, "chat-1").unwrap().is_empty());
    let items = vec![
        json!({"id": "h1", "title": "First", "task": "Do one", "state": "done", "final": "One done"}),
        json!({"id": "h2", "title": "Second", "task": "Do two", "state": "failed", "error": "Nope"}),
    ];
    helper_store::save(&store, "chat-1", &items).unwrap();
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(fixture.0.join("store/helpers/chat-1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw, json!({"version": 1, "items": items}));
    let loaded = helper_store::load(&store, "chat-1").unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0]["title"], "First");
    assert!(fixture.0.join("store/helpers/chat-1.json").is_file());
    let runtime = Runtime::new(runner::unconfigured(), Arc::new(|| 20_000));
    let handle = runtime.conversation("chat-1", &loaded).unwrap();
    let restored = runtime.stored(&handle).unwrap();
    assert_eq!(restored.len(), 2);
    assert_eq!(restored[0]["state"], "done");
    assert_eq!(restored[1]["state"], "failed");
    helper_store::save(&store, "chat-1", &[]).unwrap();
    assert!(!fixture.0.join("store/helpers/chat-1.json").exists());
    assert!(helper_store::load(&store, "chat-1").unwrap().is_empty());
}

#[test]
fn helper_store_seals_with_protection_and_keeps_source_envelope() {
    let fixture = Fixture::new();
    let store = Store::new(fixture.0.join("store"));
    let items = vec![
        json!({"id": "h1", "title": "Inspect site", "task": "Read", "state": "done", "final": "ok"}),
    ];
    store
        .write(
            "index",
            &json!({"version": 1, "chats": [{"id": "chat-1", "title": "Fixture"}]}),
        )
        .unwrap();
    // A legacy native bare array stays readable.
    store.write("helpers/legacy", &json!(items)).unwrap();
    assert_eq!(helper_store::load(&store, "legacy").unwrap(), items);

    helper_store::save_with_key(&store, "chat-1", &items, None).unwrap();
    assert_eq!(
        store.read("helpers/chat-1").unwrap().unwrap(),
        json!({"version": 1, "items": items})
    );
    let protected = scoria::protection::protect(&store, "chat-1", "pw", None).unwrap();
    let sealed = store.read("helpers/chat-1").unwrap().unwrap();
    assert_eq!(sealed["version"], 1);
    assert!(sealed.get("sealed").is_some());
    assert!(!sealed.to_string().contains("Inspect site"));
    assert!(
        helper_store::load_with_key(&store, "chat-1", None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        helper_store::load_with_key(&store, "chat-1", Some(&protected.key)).unwrap(),
        items
    );
    let opened = protected
        .key
        .open(&serde_json::from_value::<Sealed>(sealed["sealed"].clone()).unwrap())
        .unwrap();
    assert_eq!(opened["items"], json!(items));

    // A locked chat without its key keeps the sealed record untouched, like Source saveHelpers.
    let newer = vec![
        json!({"id": "h2", "title": "Second", "task": "Write", "state": "done", "final": "done"}),
    ];
    helper_store::save_with_key(&store, "chat-1", &newer, None).unwrap();
    assert_eq!(store.read("helpers/chat-1").unwrap().unwrap(), sealed);
    helper_store::save_with_key(&store, "chat-1", &newer, Some(&protected.key)).unwrap();
    assert_eq!(
        helper_store::load_with_key(&store, "chat-1", Some(&protected.key)).unwrap(),
        newer
    );
    let sealed_newer = store.read("helpers/chat-1").unwrap().unwrap();
    assert!(!sealed_newer.to_string().contains("Second"));

    let index = scoria::protection::unprotect(&store, "chat-1", &protected.key, None).unwrap();
    assert!(index["chats"][0].get("lock").is_none());
    let plain = store.read("helpers/chat-1").unwrap().unwrap();
    assert_eq!(plain, json!({"version": 1, "items": newer}));
    assert_eq!(helper_store::load(&store, "chat-1").unwrap(), newer);

    // Legacy bare arrays are sealed as Source `{items}` and unseal to the plain envelope.
    store
        .write(
            "index",
            &json!({"version": 1, "chats": [{"id": "chat-1", "title": "Fixture"}, {"id": "legacy", "title": "Legacy"}]}),
        )
        .unwrap();
    let protected = scoria::protection::protect(&store, "legacy", "pw", None).unwrap();
    let sealed = store.read("helpers/legacy").unwrap().unwrap();
    let opened = protected
        .key
        .open(&serde_json::from_value::<Sealed>(sealed["sealed"].clone()).unwrap())
        .unwrap();
    assert_eq!(opened["items"], json!(items));
    scoria::protection::unprotect(&store, "legacy", &protected.key, None).unwrap();
    assert_eq!(
        store.read("helpers/legacy").unwrap().unwrap(),
        json!({"version": 1, "items": items})
    );

    // Permanent removal works while sealed.
    store
        .write(
            "index",
            &json!({"version": 1, "chats": [{"id": "chat-1", "title": "Fixture"}]}),
        )
        .unwrap();
    helper_store::save_with_key(&store, "chat-1", &newer, Some(&protected.key)).unwrap_or(());
    helper_store::remove(&store, "chat-1").unwrap();
    assert!(store.read("helpers/chat-1").unwrap().is_none());
}
