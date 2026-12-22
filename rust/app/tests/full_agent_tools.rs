use base64::Engine;
use image::{ImageBuffer, ImageFormat, Rgba};
use scoria::{
    agent::{AgentContext, AgentEvent, AgentExtras, run_with_extras},
    agent_extra_tools::{
        MediaEndpoints, find_media_tool, format_runs, generate_image_tool, list_files_tree,
        parse_page_spec, pdf_pages_tool, read_file_multimodal, show_pictures_tool,
        video_frames_tool,
    },
    browser_agent::{
        BrowserAgentSession, paginate_readable_html, parse_key_combo, resolve_nav_target,
        schemas as browser_schemas, validate_screenshot_save_path, validate_upload_paths,
    },
    crypto::SecretKey,
    fact_keeper::{KEEP_RECORD, RecordStore, exchange, messages, pieces, touched, verdict, worth},
    permissions::{Mode, ModeHandle},
    providers::{CompletionOptions, ProviderConfig},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, atomic::AtomicBool},
    thread,
};

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("scoria-full-tools-{name}-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn spawn_loopback_http(
    handler: impl Fn(&str, &[u8]) -> (u16, String, Vec<u8>) + Send + Sync + 'static,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        while let Ok((mut stream, _)) = listener.accept() {
            let handler = handler.clone();
            thread::spawn(move || {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;
                loop {
                    let Ok(n) = stream.read(&mut tmp) else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let head = String::from_utf8_lossy(&buf[..pos]);
                        for line in head.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if let Some(end) = header_end
                        && buf.len() >= end + content_len
                    {
                        break;
                    }
                }
                let head = String::from_utf8_lossy(&buf[..header_end.unwrap_or(buf.len())]);
                let first_line = head.lines().next().unwrap_or("");
                let body = &buf[header_end.unwrap_or(buf.len())..];
                let (status, ctype, resp_body) = handler(first_line, body);
                let header = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    resp_body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&resp_body);
            });
        }
    });
    format!("http://{addr}")
}

#[test]
fn fact_keeper_matches_node_reference() {
    let entries = json!([
        {"role": "user", "text": "Deploy the Rust app on port 8080 and remember my name."},
        {
            "role": "assistant",
            "content": "Deployed on port 8080.",
            "steps": [
                {"role": "assistant", "tool_calls": [
                    {"id": "c1", "function": {"name": "record", "arguments": "{\"action\":\"add\",\"text\":\"skip\"}"}},
                    {"id": "c2", "function": {"name": "run_bash", "arguments": "{\"command\":\"cargo test\"}"}}
                ]},
                {"role": "tool", "tool_call_id": "c2", "content": "ok 42 passed"}
            ]
        },
        {"role": "multi", "picked": 1, "responses": [{"content": "first"}, {"content": "second choice"}]}
    ]);
    let script = r#"
        const fs = require('fs');
        const vm = require('vm');
        const window = { MultiChat: { pickedResponse: e => e.responses?.[e.picked] } };
        vm.runInNewContext(fs.readFileSync('src/agent/fact-keeper.js', 'utf8'), { window, console });
        const FK = window.FactKeeper;
        const input = JSON.parse(process.argv[1]);
        const ex = FK.exchange(input);
        const pcs = FK.pieces('a\nb\nc');
        const wr = FK.worth(input);
        const t1 = FK.touched(input, 'record');
        const t2 = FK.touched(input, 'memory');
        const msgs = FK.messages({ exchange: ex, record: 'old rec', memory: 'm1: user is Bob', memoryOn: true, most: 40000 });
        const v = FK.verdict('prefix {"record":[{"add":"port 8080"},{"old":"a","new":""}],"memory":[{"save":"Uses Rust"},{"id":"[m1]","text":"Bob uses Rust"}]} suffix');
        console.log(JSON.stringify({ ex, pcs, wr, t1, t2, msgs, v }));
    "#;
    let out = Command::new("node")
        .args(["-e", script, &entries.to_string()])
        .current_path_fix()
        .output()
        .expect("node must run");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let expected: Value = serde_json::from_slice(&out.stdout).unwrap();
    let arr = entries.as_array().unwrap();
    assert_eq!(exchange(arr), expected["ex"].as_str().unwrap());
    assert_eq!(json!(pieces("a\nb\nc")), expected["pcs"]);
    assert_eq!(worth(arr), expected["wr"].as_bool().unwrap());
    assert_eq!(touched(arr, "record"), expected["t1"].as_bool().unwrap());
    assert_eq!(touched(arr, "memory"), expected["t2"].as_bool().unwrap());
    assert_eq!(
        json!(messages(
            &exchange(arr),
            "old rec",
            "m1: user is Bob",
            true,
            40_000
        )),
        expected["msgs"]
    );
    let parsed_v = verdict(
        "prefix {\"record\":[{\"add\":\"port 8080\"},{\"old\":\"a\",\"new\":\"\"}],\"memory\":[{\"save\":\"Uses Rust\"},{\"id\":\"[m1]\",\"text\":\"Bob uses Rust\"}]} suffix",
    );
    assert_eq!(serde_json::to_value(&parsed_v).unwrap(), expected["v"]);
}

trait CmdExt {
    fn current_path_fix(&mut self) -> &mut Self;
}
impl CmdExt for Command {
    fn current_path_fix(&mut self) -> &mut Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        self.current_dir(root)
    }
}

#[test]
fn record_store_sealed_and_unsealed_round_trip() {
    let dir = TempDir::new("record");
    let store = Store::new(dir.0.join("store"));
    let key = SecretKey::random();
    let rec = RecordStore::new(store.clone(), "chat-1", Some(key.clone()));

    let added = rec
        .execute_tool(
            &json!({"action": "add", "text": "Port is 8080"}),
            KEEP_RECORD,
        )
        .unwrap();
    assert!(added.contains("Added"));
    let raw = store.read("record/chat-1").unwrap().unwrap();
    assert!(raw.get("sealed").is_some());
    assert!(raw.get("text").is_none());

    // Locked access fails cleanly
    let locked = RecordStore::new(store.clone(), "chat-1", None);
    assert!(locked.read().is_err());

    let note = rec.context_note().unwrap().unwrap();
    assert!(note.contains("Port is 8080"));
    rec.execute_tool(
        &json!({"action": "edit", "old_text": "Port is 8080", "new_text": "Port is 9090"}),
        KEEP_RECORD,
    )
    .unwrap();
    assert!(rec.read().unwrap().contains("Port is 9090"));

    let v =
        verdict(r#"{"record":[{"add":"Uses SQLite"}],"memory":[{"save":"Prefers dark mode"}]}"#);
    rec.apply_verdict(&v, Some(&store), KEEP_RECORD).unwrap();
    assert!(rec.read().unwrap().contains("Uses SQLite"));
}

#[test]
fn multimodal_read_file_and_list_files_tree() {
    let dir = TempDir::new("files");
    let cwd = dir.0.join("work");
    let priv_dir = dir.0.join("private");
    fs::create_dir_all(cwd.join("node_modules/pkg")).unwrap();
    fs::create_dir_all(cwd.join("src")).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();

    fs::write(cwd.join("src/main.rs"), "line1\nline2\nline3\n").unwrap();
    fs::write(cwd.join("node_modules/pkg/index.js"), "ignored").unwrap();

    // PNG image
    let mut png = Cursor::new(Vec::new());
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_pixel(4, 4, Rgba([255, 0, 0, 255]));
    img.write_to(&mut png, ImageFormat::Png).unwrap();
    fs::write(cwd.join("pic.png"), png.into_inner()).unwrap();

    let txt = read_file_multimodal(
        &json!({"path": "src/main.rs", "offset": 2, "limit": 1}),
        &cwd,
        &priv_dir,
    )
    .unwrap();
    assert!(txt.text.contains("Lines 2–2 of 4"));
    assert!(txt.text.contains("line2"));

    let pic = read_file_multimodal(&json!({"path": "pic.png"}), &cwd, &priv_dir).unwrap();
    assert!(pic.text.contains("4×4"));
    assert_eq!(pic.images.len(), 1);
    assert!(
        pic.images[0]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/webp;base64,")
    );

    let tree = list_files_tree(&json!({"depth": 2}), &cwd, &priv_dir).unwrap();
    assert!(tree.text.contains("node_modules/  (not expanded)"));
    assert!(tree.text.contains("src/"));
    assert!(tree.text.contains("pic.png"));
}

#[test]
fn pdf_runs_and_synthetic_video_frames() {
    assert_eq!(format_runs(&[1, 2, 3, 7, 9, 10]), "1–3, 7, 9–10");
    let (pages, limited) = parse_page_spec("1-3, 5, 8-12").unwrap();
    assert_eq!(pages, vec![1, 2, 3, 5, 8, 9]);
    assert!(limited);

    // Minimal valid single-page PDF
    let dir = TempDir::new("media");
    let cwd = dir.0.join("work");
    let priv_dir = dir.0.join("priv");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();
    if Command::new("pdftoppm").arg("-v").output().is_ok() {
        let pdf_bytes = b"%PDF-1.4\n1 0 obj<< /Type /Catalog /Pages 2 0 R >>endobj\n2 0 obj<< /Type /Pages /Kids [3 0 R] /Count 1 >>endobj\n3 0 obj<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>endobj\nxref\n0 4\n0000000000 65535 f \n0000000009 00000 n \n0000000058 00000 n \n0000000115 00000 n \ntrailer<< /Size 4 /Root 1 0 R >>\nstartxref\n190\n%%EOF\n";
        fs::write(cwd.join("test.pdf"), pdf_bytes).unwrap();
        let res =
            pdf_pages_tool(&json!({"path": "test.pdf", "pages": "1"}), &cwd, &priv_dir).unwrap();
        assert_eq!(res.images.len(), 1);
        assert!(res.text.contains("Page 1 follows as a picture"));
    }

    if Command::new("ffmpeg").arg("-version").output().is_ok() {
        let vid = cwd.join("sample.mp4");
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=64x64:rate=10",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&vid)
            .status()
            .unwrap();
        assert!(status.success());
        let out_dir = cwd.join("frames_out");
        let res = video_frames_tool(
            &json!({"path": "sample.mp4", "count": 2, "save_to": "frames_out"}),
            &cwd,
            &priv_dir,
        )
        .unwrap();
        assert_eq!(res.images.len(), 2);
        assert!(res.text.contains("Saved 2 frames as PNG files"));
        assert_eq!(fs::read_dir(&out_dir).unwrap().count(), 2);
    }
}

#[test]
fn find_media_generate_image_and_show_pictures_loopback() {
    let dir = TempDir::new("netmedia");
    let cwd = dir.0.join("work");
    let priv_dir = dir.0.join("priv");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();

    let mut png_cur = Cursor::new(Vec::new());
    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_pixel(2, 2, Rgba([0, 128, 255, 255]));
    img.write_to(&mut png_cur, ImageFormat::Png).unwrap();
    let png_bytes = png_cur.into_inner();
    fs::write(cwd.join("ref.png"), &png_bytes).unwrap();
    let b64_png = base64::engine::general_purpose::STANDARD.encode(&png_bytes);

    let base = spawn_loopback_http(move |req, _body| {
        if req.contains("/images/search") {
            let html = r#"<a class="iusc" m='{"t":"Pasta [1]","turl":"https://tse1.mm.bing.net/th?id=OIP.abc","purl":"https://example.com/a (1)"}'></a>"#;
            (200, "text/html".into(), html.as_bytes().to_vec())
        } else if req.contains("/youtube") {
            let html = r#"<script>var ytInitialData = {"videoRenderer":{"videoId":"dQw4w9WgXcQ","title":{"simpleText":"Demo"},"ownerText":{"runs":[{"text":"Channel"}]},"lengthText":{"simpleText":"3:32"},"shortViewCountText":{"simpleText":"1M views"},"publishedTimeText":{"simpleText":"1 year ago"}}};</script>"#;
            (200, "text/html".into(), html.as_bytes().to_vec())
        } else if req.contains("/v1/images/") {
            let json = format!(r#"{{"data":[{{"b64_json":"{b64_png}"}}]}}"#);
            (200, "application/json".into(), json.into_bytes())
        } else if req.contains("/pic.png") {
            (200, "image/png".into(), png_bytes.clone())
        } else {
            (404, "text/plain".into(), b"not found".to_vec())
        }
    });

    let endpoints = MediaEndpoints {
        bing_images: format!("{base}/images/search"),
        youtube_search: format!("{base}/youtube"),
        search_endpoints: [format!("{base}/ddg"), format!("{base}/bing")],
        openai_base: base.clone(),
    };
    let cancel = AtomicBool::new(false);

    let pics = find_media_tool(&json!({"query": "pasta"}), &endpoints, &cancel).unwrap();
    assert!(
        pics.text
            .contains("https://tse1.mm.bing.net/th?id=OIP.abc&w=720&rs=1&p=0")
    );
    assert!(pics.text.contains("https://example.com/a%20%281%29"));

    let vids = find_media_tool(
        &json!({"query": "demo", "kind": "videos"}),
        &endpoints,
        &cancel,
    )
    .unwrap();
    assert!(
        vids.text
            .contains("[Demo · Channel · 3:32](https://www.youtube.com/watch?v=dQw4w9WgXcQ)")
    );

    let generated = generate_image_tool(
        &json!({"prompt": "blue square", "ref": "ref.png"}),
        "sk-test",
        &endpoints.openai_base,
        &cwd,
        &priv_dir,
    )
    .unwrap();
    assert_eq!(generated.images.len(), 1);
    assert!(
        generate_image_tool(
            &json!({"prompt": "x", "ref": "../outside.png"}),
            "sk-test",
            &endpoints.openai_base,
            &cwd,
            &priv_dir,
        )
        .is_err()
    );

    let shown = show_pictures_tool(
        &json!({"pictures": [
            {"caption": "Local", "path": "ref.png"},
            {"caption": "Remote", "url": format!("{base}/pic.png")}
        ]}),
        &cwd,
        &priv_dir,
        None,
        &cancel,
    )
    .unwrap();
    assert_eq!(shown.images.len(), 2);
    assert!(show_pictures_tool(
        &json!({"pictures": [{"caption": "Meta", "url": "http://169.254.169.254/latest/meta-data/"}]}),
        &cwd,
        &priv_dir,
        None,
        &cancel,
    )
    .is_err());
}

#[test]
fn browser_agent_helpers_and_loop_integration() {
    assert_eq!(browser_schemas().len(), 13);
    assert!(
        browser_schemas()
            .iter()
            .any(|s| s["function"]["name"] == "browser_dialog")
    );
    assert_eq!(parse_key_combo("Control+Shift+A"), ("A".into(), 10));
    assert_eq!(parse_key_combo("Enter"), ("Enter".into(), 0));
    assert_eq!(resolve_nav_target("example.com"), "https://example.com");
    assert!(resolve_nav_target("rust gpui docs").starts_with("https://www.google.com/search?q="));

    let dir = TempDir::new("browser-checks");
    let cwd = dir.0.join("work");
    let priv_dir = dir.0.join("priv");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&priv_dir).unwrap();
    fs::write(cwd.join("existing.png"), b"old").unwrap();
    fs::write(cwd.join("upload.txt"), b"hello").unwrap();

    // Never overwrites existing file or writes into private dir
    assert!(validate_screenshot_save_path(&cwd, &priv_dir, "existing.png").is_err());
    assert!(validate_screenshot_save_path(&cwd, &priv_dir, "../priv/a.png").is_err());
    assert!(validate_screenshot_save_path(&cwd, &priv_dir, "fresh.png").is_ok());

    assert!(validate_upload_paths(&cwd, &priv_dir, &["upload.txt"]).is_ok());
    assert!(validate_upload_paths(&cwd, &priv_dir, &["../priv/x"]).is_err());
    assert!(validate_upload_paths(&cwd, &priv_dir, &[]).is_err());

    let long_html = format!(
        "<html><title>T</title><body>{}</body></html>",
        "a".repeat(45_000)
    );
    let page1 = paginate_readable_html("https://example.com", &long_html, 0);
    assert!(page1.contains("Call browser_read with start=40000"));

    // Verify full agent loop wires `record` tool end-to-end against loopback OpenAI provider
    let store = Store::new(priv_dir.join("store"));
    let rec = RecordStore::new(store, "chat-loop", None);
    let step = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let step_srv = step.clone();
    let llm_url = spawn_loopback_http(move |_req, _body| {
        let idx = step_srv.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let payload = if idx == 0 {
            json!({
                "choices": [{
                    "index": 0,
                    "delta": {
                        "role": "assistant",
                        "tool_calls": [{
                            "index": 0,
                            "id": "call_rec_1",
                            "type": "function",
                            "function": {
                                "name": "record",
                                "arguments": "{\"action\":\"add\",\"text\":\"Server runs on port 4000\"}"
                            }
                        }]
                    },
                    "finish_reason": "tool_calls"
                }]
            })
        } else {
            json!({
                "choices": [{
                    "index": 0,
                    "delta": {"role": "assistant", "content": "Saved to record."},
                    "finish_reason": "stop"
                }]
            })
        };
        let sse = format!("data: {payload}\n\ndata: [DONE]\n\n");
        (200, "text/event-stream".into(), sse.into_bytes())
    });

    let cfg = ProviderConfig {
        id: "compatible".into(),
        name: "Compatible".into(),
        api_key: "sk-test".into(),
        base_url: llm_url,
        model: "gpt-4o-mini".into(),
        ..ProviderConfig::default()
    };
    let scope = AgentContext {
        plans: None,
        questions: None,
        quiet: false,
        rules: None,
        compaction: None,
        project: false,
        cwd: cwd.clone(),
        private_root: priv_dir.clone(),
        permission_mode: ModeHandle::new(Mode::Full),
        permission_grants: None,
        mcp: BTreeMap::new(),
        skills: None,
        routines: None,
        helpers: None,
    };
    let extras = AgentExtras {
        record: Some(rec.clone()),
        ..AgentExtras::default()
    };
    let cancel = AtomicBool::new(false);
    let out = run_with_extras(
        &cfg,
        &[json!({"role": "user", "content": "Note port 4000"})],
        "You are helpful.",
        &scope,
        &CompletionOptions::default(),
        &extras,
        |ev| {
            if let AgentEvent::Approval { reply, .. } = ev {
                let _ = reply.send(false);
            }
        },
        &cancel,
    )
    .unwrap();
    assert_eq!(out["content"], "Saved to record.");
    assert!(rec.read().unwrap().contains("Server runs on port 4000"));
    let _: fn(Arc<scoria::browser::Browser>, String) -> BrowserAgentSession =
        BrowserAgentSession::new;
}
