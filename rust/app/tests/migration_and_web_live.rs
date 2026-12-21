use scoria::{
    migration::{
        apply_preferences_if_unmigrated, extract_preferences, import_keys_bin,
        migrate_openghost_home, read_chromium_local_storage, rewrite_library_index_paths,
    },
    model::Library,
    store::Store,
    web_live::{LiveWebServices, register_live_channels},
    web_server::{Bridge, ShimState, WS_PATH, WebServer},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::Command,
    sync::Arc,
    thread,
};
use tungstenite::{Message, http::Request};

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("scoria-mig-web-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn encode_varint32(mut n: usize, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push(((n & 0x7f) | 0x80) as u8);
        n >>= 7;
    }
    out.push(n as u8);
}

fn build_leveldb_log(records: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for rec in records {
        let crc = 0u32.to_le_bytes();
        let len = (rec.len() as u16).to_le_bytes();
        out.extend_from_slice(&crc);
        out.extend_from_slice(&len);
        out.push(1); // Full record
        out.extend_from_slice(rec);
    }
    out
}

fn build_write_batch(seq: u64, ops: &[(u8, &[u8], &[u8])]) -> Vec<u8> {
    let mut batch = Vec::new();
    batch.extend_from_slice(&seq.to_le_bytes());
    batch.extend_from_slice(&(ops.len() as u32).to_le_bytes());
    for (tag, k, v) in ops {
        batch.push(*tag);
        encode_varint32(k.len(), &mut batch);
        batch.extend_from_slice(k);
        if *tag == 1 {
            encode_varint32(v.len(), &mut batch);
            batch.extend_from_slice(v);
        }
    }
    batch
}

#[test]
fn migrate_openghost_home_and_library_index() {
    let dir = TempDir::new("home");
    let home = &dir.0;
    fs::create_dir_all(home.join("OpenGhost/Chats/c1")).unwrap();
    fs::create_dir_all(home.join("OpenGhost/Chats/c2")).unwrap();
    fs::create_dir_all(home.join("Scoria/Chats/c2")).unwrap();
    fs::write(home.join("OpenGhost/Chats/c1/note.txt"), "old1").unwrap();
    fs::write(home.join("OpenGhost/Chats/c2/note.txt"), "old2").unwrap();
    fs::write(home.join("Scoria/Chats/c2/note.txt"), "keep2").unwrap();
    fs::write(home.join("OpenGhost/rules.json"), "[]").unwrap();

    let summary = migrate_openghost_home(home).unwrap();
    assert_eq!(summary.moved_dirs, 1);
    assert_eq!(summary.moved_files, 1);
    assert_eq!(summary.skipped_existing, 1);
    assert_eq!(
        fs::read_to_string(home.join("Scoria/Chats/c1/note.txt")).unwrap(),
        "old1"
    );
    assert_eq!(
        fs::read_to_string(home.join("Scoria/Chats/c2/note.txt")).unwrap(),
        "keep2"
    );
    assert!(home.join("Scoria/rules.json").is_file());

    let store = Store::new(home.join("store"));
    let old_folder = home
        .join("OpenGhost/Chats/c1")
        .to_string_lossy()
        .into_owned();
    store
        .write(
            "index",
            &json!({
                "version": 1,
                "folders": [],
                "chats": [{"id": "c1", "title": "One", "folder": old_folder}]
            }),
        )
        .unwrap();

    let _updated = rewrite_library_index_paths(&store, home).unwrap();
    let reloaded = Library::load(&store).unwrap();
    assert!(reloaded.chats[0].folder.contains("Scoria/Chats/c1"));
}

#[test]
fn chromium_leveldb_local_storage_and_idempotent_prefs() {
    let dir = TempDir::new("ls");
    let ldb = dir.0.join("Local Storage/leveldb");
    fs::create_dir_all(&ldb).unwrap();

    // Test both \x01 UTF-8 and \x00 UTF-16LE values, plus sequence override & tombstone
    let utf16_dark: Vec<u8> = "dark"
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let mut v_utf16 = vec![0x00];
    v_utf16.extend_from_slice(&utf16_dark);

    let b1 = build_write_batch(
        1,
        &[
            (1, b"_file://\x00\x01openghost.lang", b"\x01en"),
            (1, b"_file://\x00\x01openghost.theme", &v_utf16),
            (1, b"_file://\x00\x01openghost.width", b"\x01wide"),
            (1, b"_file://\x00\x01openghost.backdrop.dark", b"\x01pic-1"),
        ],
    );
    let b2 = build_write_batch(
        10,
        &[
            (1, b"_file://\x00\x01openghost.lang", b"\x01ru"),
            (0, b"_file://\x00\x01openghost.width", b""),
        ],
    );
    fs::write(ldb.join("000003.log"), build_leveldb_log(&[b1, b2])).unwrap();

    let ls = read_chromium_local_storage(&dir.0).unwrap();
    assert_eq!(ls.get("openghost.lang").map(String::as_str), Some("ru"));
    assert_eq!(ls.get("openghost.theme").map(String::as_str), Some("dark"));
    assert!(!ls.contains_key("openghost.width"));

    let imported = extract_preferences(&ls);
    let store = Store::new(dir.0.join("store"));
    let backdrops = dir.0.join("backdrops");
    assert!(apply_preferences_if_unmigrated(&store, &imported, Some(&backdrops)).unwrap());
    let prefs = store.read("native-preferences").unwrap().unwrap();
    assert_eq!(prefs["language"], "ru");
    assert_eq!(prefs["theme"], "dark");
    assert_eq!(prefs["migratedFromElectron"], true);
    assert!(backdrops.join("picks.json").is_file());

    // Idempotent: second call does not overwrite user edits
    store
        .update("native-preferences", |v| {
            let mut obj = v.unwrap().as_object().unwrap().clone();
            obj.insert("language".into(), json!("fr"));
            Ok(Value::Object(obj))
        })
        .unwrap();
    assert!(!apply_preferences_if_unmigrated(&store, &imported, Some(&backdrops)).unwrap());
    assert_eq!(
        store.read("native-preferences").unwrap().unwrap()["language"],
        "fr"
    );
}

#[test]
fn import_keys_bin_plaintext_v10_v11_and_dpapi_fallback() {
    let dir = TempDir::new("keys");
    let auth_dir = dir.0.join("store/auth");
    fs::create_dir_all(&auth_dir).unwrap();

    // 1) Plaintext JSON
    fs::write(
        auth_dir.join("keys.bin"),
        br#"{"openai":"sk-plain","ignored":"x","anthropic":"sk-ant"}"#,
    )
    .unwrap();
    let mut saved = BTreeMap::new();
    let rep = import_keys_bin(
        &dir.0,
        |_| None,
        |p, k| {
            saved.insert(p.to_owned(), k.to_owned());
            Ok(())
        },
    )
    .unwrap();
    assert!(rep.was_plaintext);
    assert_eq!(saved.get("openai").map(String::as_str), Some("sk-plain"));
    assert!(!saved.contains_key("ignored"));

    // 2) Linux v10 ("peanuts") and v11 (custom secret) generated by Node crypto
    for (prefix, secret) in [("v10", "peanuts"), ("v11", "my-keyring-secret")] {
        let script = r#"
            const crypto = require('crypto');
            const [prefix, secret, payload] = process.argv.slice(1);
            const key = crypto.pbkdf2Sync(Buffer.from(secret), Buffer.from('saltysalt'), 1, 16, 'sha1');
            const iv = Buffer.alloc(16, 0x20);
            const cipher = crypto.createCipheriv('aes-128-cbc', key, iv);
            const enc = Buffer.concat([Buffer.from(prefix), cipher.update(payload, 'utf8'), cipher.final()]);
            process.stdout.write(enc);
        "#;
        let out = Command::new("node")
            .args([
                "-e",
                script,
                prefix,
                secret,
                r#"{"openai":"sk-enc-1","deepseek":"sk-ds-2"}"#,
            ])
            .output()
            .unwrap();
        assert!(out.status.success());
        fs::write(auth_dir.join("keys.bin"), &out.stdout).unwrap();
        let mut out_map = BTreeMap::new();
        let rep = import_keys_bin(
            &dir.0,
            |svc| (svc == "Chrome Safe Storage").then(|| secret.as_bytes().to_vec()),
            |p, k| {
                out_map.insert(p.to_owned(), k.to_owned());
                Ok(())
            },
        )
        .unwrap();
        assert!(!rep.was_plaintext);
        assert!(!rep.unsupported_platform_ciphertext);
        assert_eq!(out_map.get("openai").map(String::as_str), Some("sk-enc-1"));
        assert_eq!(out_map.get("deepseek").map(String::as_str), Some("sk-ds-2"));
    }

    // 3) Unsupported DPAPI / wrong secret does not panic or corrupt
    fs::write(
        auth_dir.join("keys.bin"),
        b"v10\x01\x02\x03\x04\x05\x06\x07\x08\x09\x0a\x0b\x0c\x0d\x0e\x0f\x10",
    )
    .unwrap();
    let rep = import_keys_bin(&dir.0, |_| None, |_, _| Ok(())).unwrap();
    assert!(rep.unsupported_platform_ciphertext);
}

#[test]
fn live_web_server_websocket_channels_end_to_end() {
    let dir = TempDir::new("weblive");
    let store = Store::new(dir.0.join("store"));
    let cwd = dir.0.join("work");
    let web_root = dir.0.join("web");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&web_root).unwrap();
    fs::write(
        web_root.join("index.html"),
        "<html><body>Scoria</body></html>",
    )
    .unwrap();

    // Loopback SSE provider for llm:start
    let llm_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let llm_addr = llm_listener.local_addr().unwrap();
    thread::spawn(move || {
        while let Ok((mut stream, _)) = llm_listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let sse = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"Hello from live web!"},"finish_reason":"stop"}]})
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
                sse.len()
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let bridge = Arc::new(Bridge::new());
    let live = Arc::new(LiveWebServices::new(
        dir.0.clone(),
        store.clone(),
        cwd.clone(),
    ));
    register_live_channels(&bridge, live);

    let server = WebServer::new_with_port(
        web_root,
        dir.0.clone(),
        bridge,
        Arc::new(ShimState::default),
        0,
    );
    let status = server.set_enabled(true).unwrap();
    let port = status["port"].as_u64().unwrap();
    let addr = format!("127.0.0.1:{port}");
    let stream = TcpStream::connect(&addr).unwrap();
    let request = Request::builder()
        .uri(format!("ws://{addr}{WS_PATH}"))
        .header("Host", &addr)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .body(())
        .unwrap();
    let (mut ws, _) = tungstenite::client(request, stream).unwrap();

    let call =
        |ws: &mut tungstenite::WebSocket<TcpStream>, id: u64, ch: &str, args: Value| -> Value {
            ws.send(Message::Text(
                json!({"t": "invoke", "id": id, "channel": ch, "args": args})
                    .to_string()
                    .into(),
            ))
            .unwrap();
            loop {
                let msg = ws.read().unwrap();
                if let Message::Text(txt) = msg {
                    let v: Value = serde_json::from_str(&txt).unwrap();
                    if v["t"] == "result" && v["id"] == id {
                        return v;
                    }
                }
            }
        };

    let r1 = call(&mut ws, 1, "lang:set", json!(["uk"]));
    assert_eq!(r1["value"], true);
    let r2 = call(&mut ws, 2, "lang:get", json!([]));
    assert_eq!(r2["value"]["language"], "uk");

    let r3 = call(
        &mut ws,
        3,
        "calendar:import",
        json!([
            "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:u1\nDTSTART:20261221T100000Z\nSUMMARY:Standup\nEND:VEVENT\nEND:VCALENDAR"
        ]),
    );
    assert_eq!(r3["value"]["added"], 1);

    let m1 = call(&mut ws, 4, "tool:mark", json!([cwd.to_string_lossy()]));
    let token = m1["value"].as_str().unwrap().to_owned();
    fs::write(cwd.join("new.txt"), "hello").unwrap();
    let m2 = call(
        &mut ws,
        5,
        "tool:changes",
        json!([token, cwd.to_string_lossy()]),
    );
    assert_eq!(m2["value"]["added"], json!(["new.txt"]));

    let b1 = call(&mut ws, 6, "basalt:status", json!([]));
    assert_eq!(b1["value"]["running"], false);

    // llm:start streaming test
    let l1 = call(
        &mut ws,
        7,
        "llm:start",
        json!([{
            "id": "req-1",
            "config": {
                "id": "compatible",
                "base_url": format!("http://{llm_addr}"),
                "model": "test-model",
                "api_key": "k"
            },
            "messages": [{"role": "user", "content": "Hi"}]
        }]),
    );
    assert_eq!(l1["value"]["id"], "req-1");

    // Wait for llm:event done
    let mut got_done = false;
    for _ in 0..20 {
        let msg = ws.read().unwrap();
        if let Message::Text(txt) = msg {
            let v: Value = serde_json::from_str(&txt).unwrap();
            if v["t"] == "event" && v["channel"] == "llm:event" && v["args"][0]["type"] == "done" {
                assert_eq!(v["args"][0]["content"], "Hello from live web!");
                got_done = true;
                break;
            }
        }
    }
    assert!(got_done);
}
