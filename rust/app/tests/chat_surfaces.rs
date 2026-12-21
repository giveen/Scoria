use chrono::Local;
use scoria::{
    chat_export::{Format, Labels},
    crypto::SecretKey,
    model::{Chat, Library},
    multi_chat::{
        FUSE_SLOT, MAX_MODELS, MiniChatState, MiniChatStore, MultiEntry, MultiSelection,
        MultiSlotRequest, run_fuse, run_multi,
    },
    onboarding::{
        WelcomeTour, mark_whats_new_seen, release_for, should_show_whats_new,
        whats_new_picture_path,
    },
    providers::{CompletionOptions, ProviderConfig},
    store::Store,
    transcript_ux::{
        FoldState, compute_visible_window, day_boundaries, export_saved_chat, fold_preview,
        format_day_divider, format_quote, search_library, should_fold, wrap_selection_index,
    },
    turn_queue::{
        ThinkingPhase, TurnQueue, format_thinking_elapsed, parse_predictions, prediction_messages,
    },
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    thread,
};

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "scoria-chat-surfaces-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn spawn_sse_server(handler: impl Fn(&str) -> String + Send + Sync + 'static) -> String {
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
                let body =
                    String::from_utf8_lossy(&buf[header_end.unwrap_or(buf.len())..]).into_owned();
                let content = handler(&body);
                let chunk = json!({
                    "choices": [{
                        "index": 0,
                        "delta": {"role": "assistant", "content": content},
                        "finish_reason": "stop"
                    }]
                });
                let sse = format!("data: {chunk}\n\ndata: [DONE]\n\n");
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sse}",
                    sse.len()
                );
                let _ = stream.write_all(resp.as_bytes());
            });
        }
    });
    format!("http://{addr}")
}

#[test]
fn multi_chat_concurrent_and_fusion_and_mini_store() {
    let mut sel = MultiSelection::default();
    for i in 0..MAX_MODELS {
        assert!(sel.add(format!("model-{i}"), "", "standard").is_ok());
    }
    assert!(sel.add("model-overflow", "", "standard").is_err());

    let url = spawn_sse_server(|body| {
        if body.contains("Synthesize one clear") {
            "Fused answer".into()
        } else if body.contains("model-a") {
            "Answer A".into()
        } else {
            "Answer B".into()
        }
    });

    let reqs = vec![
        MultiSlotRequest {
            slot_id: "s1".into(),
            config: ProviderConfig {
                id: "compatible".into(),
                base_url: url.clone(),
                model: "model-a".into(),
                api_key: "k".into(),
                ..Default::default()
            },
            options: CompletionOptions::default(),
        },
        MultiSlotRequest {
            slot_id: "s2".into(),
            config: ProviderConfig {
                id: "compatible".into(),
                base_url: url.clone(),
                model: "model-b".into(),
                api_key: "k".into(),
                ..Default::default()
            },
            options: CompletionOptions::default(),
        },
    ];
    let cancel = AtomicBool::new(false);
    let mut entry = run_multi(
        &reqs,
        &[json!({"role": "user", "content": "Compare"})],
        "",
        |_, _| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(entry.responses.len(), 2);
    assert_eq!(entry.responses[0].content, "Answer A");
    assert_eq!(entry.responses[1].content, "Answer B");

    entry.picked = Some(1);
    assert_eq!(entry.picked_response().unwrap().content, "Answer B");

    let fused = run_fuse(
        &reqs[0].config,
        &CompletionOptions::default(),
        "Compare",
        &entry,
        |_| {},
        &cancel,
    )
    .unwrap();
    assert_eq!(fused.slot, FUSE_SLOT);
    assert_eq!(fused.content, "Fused answer");
    entry.fused = Some(Box::new(fused));

    let val = entry.to_value();
    let parsed = MultiEntry::from_value(&val).unwrap();
    assert_eq!(parsed.picked, Some(1));
    assert_eq!(parsed.fused.as_ref().unwrap().content, "Fused answer");

    // Sealed mini chat store
    let dir = TempDir::new("mini");
    let store = Store::new(dir.0.join("store"));
    let key = SecretKey::random();
    let mini = MiniChatStore::new(store.clone(), "chat-x", Some(key.clone()));
    mini.save(&MiniChatState {
        quote: "selected text".into(),
        message_index: Some(2),
        messages: vec![json!({"role": "user", "content": "Explain"})],
        apart: "tab-1".into(),
    })
    .unwrap();
    assert!(
        MiniChatStore::new(store.clone(), "chat-x", None)
            .load()
            .is_err()
    );
    let loaded = mini.load().unwrap();
    assert_eq!(loaded.quote, "selected text");
    mini.remove().unwrap();
    assert!(mini.load().unwrap().messages.is_empty());
}

#[test]
fn turn_queue_predictions_and_thinking() {
    let q = TurnQueue::new();
    q.set_active(true);
    let id1 = q.enqueue("First queued", vec![], 100);
    let id2 = q.enqueue("Second queued", vec![], 200);
    assert_eq!(q.snapshot().pending, 2);
    assert!(q.edit(&id2, "Second edited"));
    assert_eq!(q.promote_interjection(Some(&id1)), 1);
    let inter = q.take_interjections();
    assert_eq!(inter.len(), 1);
    assert_eq!(inter[0].text, "First queued");

    let cancel = AtomicBool::new(false);
    let now = q.prepare_send_now(Some(&id2), &cancel).unwrap();
    assert!(cancel.load(std::sync::atomic::Ordering::Acquire));
    assert_eq!(now.text, "Second edited");
    assert!(q.pop_next_turn().is_none());

    let msgs = prediction_messages("How?", "Like this.", "en");
    assert_eq!(msgs.len(), 1);
    let preds =
        parse_predictions("Here: [\"Show an example\", \"show an example\", \"Explain more\"]");
    assert_eq!(preds, vec!["Show an example", "Explain more"]);

    assert_eq!(ThinkingPhase::Tool(2).label(), "Running 2 tools");
    assert_eq!(format_thinking_elapsed(1500), "1.5s");
    assert_eq!(format_thinking_elapsed(75_000), "1m 15s");
}

#[test]
fn transcript_ux_dates_folding_virtualization_spotlight_and_export() {
    let today = Local::now().date_naive();
    let now_ts = Local::now().timestamp_millis();
    let yest_ts = (Local::now() - chrono::Duration::days(1)).timestamp_millis();
    assert_eq!(format_day_divider(now_ts, today, "en"), "Today");
    assert_eq!(format_day_divider(yest_ts, today, "ru"), "Вчера");

    let bounds = day_boundaries(
        &[
            json!({"ts": yest_ts}),
            json!({"ts": yest_ts + 1000}),
            json!({"ts": now_ts}),
        ],
        today,
        "en",
    );
    assert_eq!(bounds.len(), 2);
    assert_eq!(bounds[0].0, 0);
    assert_eq!(bounds[1].0, 2);

    let long_msg = (0..40)
        .map(|i| format!("Line {i}"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(should_fold(&long_msg));
    assert!(!should_fold("short"));
    assert!(fold_preview(&long_msg).lines().count() <= 14);
    let mut folds = FoldState::default();
    assert!(folds.toggle("m1"));
    assert!(folds.is_expanded("m1"));
    assert!(!folds.toggle("m1"));

    // Virtualization across 1000 items with pinned index 5
    let heights = vec![50.0; 1000];
    let win = compute_visible_window(&heights, 25_000.0, 500.0, 100.0, &[5]);
    assert_eq!(win.start, 5);
    assert!(win.end >= 512);
    assert_eq!(win.top_spacer_px, 250.0);

    assert_eq!(format_quote("a\nb"), "> a\n> b\n\n");
    assert_eq!(wrap_selection_index(0, 4, -1), 3);

    // Spotlight + inactive chat export
    let dir = TempDir::new("ux");
    let store = Store::new(dir.0.join("store"));
    let key = SecretKey::random();
    let mut lib = Library::default();
    lib.chats.push(Chat {
        id: "open-chat".into(),
        title: "Rust GPUI Guide".into(),
        updated: 200,
        ..Default::default()
    });
    lib.chats.push(Chat {
        id: "locked-chat".into(),
        title: "Secret".into(),
        updated: 300,
        extra: [("lock".into(), json!(true))].into_iter().collect(),
        ..Default::default()
    });
    store
        .write(
            "chats/open-chat",
            &json!({"title": "Rust GPUI Guide", "messages": [{"role": "user", "text": "GPUI layout"}, {"role": "assistant", "content": "Use div()."}]}),
        )
        .unwrap();
    let sealed_body =
        json!({"title": "Secret", "messages": [{"role": "user", "text": "GPUI secret"}]});
    store
        .write(
            "chats/locked-chat",
            &json!({"version": 1, "sealed": key.seal(&sealed_body).unwrap()}),
        )
        .unwrap();

    let unlocked = BTreeSet::new();
    let found = search_library(&store, &lib, "gpui", &unlocked);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].chat_id, "open-chat");

    let labels = Labels {
        you: "You".into(),
        scoria: "Scoria".into(),
        compacted: "Compacted".into(),
    };
    assert!(
        export_saved_chat(&store, &lib, "locked-chat", None, Format::Markdown, &labels).is_err()
    );
    let (fname, bytes) = export_saved_chat(
        &store,
        &lib,
        "locked-chat",
        Some(&key),
        Format::Markdown,
        &labels,
    )
    .unwrap();
    assert_eq!(fname, "Secret.md");
    assert!(String::from_utf8_lossy(&bytes).contains("GPUI secret"));
}

#[test]
fn onboarding_whats_new_and_welcome_tour() {
    let dir = TempDir::new("onboard");
    let store = Store::new(dir.0.join("store"));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(release_for("1.6.2").is_some());
    assert!(whats_new_picture_path(&root, "1.6.0", "compare", false, "en").is_some());
    assert!(whats_new_picture_path(&root, "1.6.0", "compare", true, "uk").is_some());

    // Fresh install skips What's New and shows WelcomeTour
    assert!(!should_show_whats_new(&store, "1.6.2", false).unwrap());
    let mut tour = WelcomeTour::load(&store, false, false).unwrap();
    assert!(!tour.completed);
    tour.next();
    assert_eq!(tour.step, 1);
    tour.finish(&store, 1000).unwrap();
    assert!(tour.completed);

    // Existing user upgrading to 1.6.2 sees What's New once
    assert!(should_show_whats_new(&store, "1.6.2", true).unwrap());
    mark_whats_new_seen(&store, "1.6.2", 2000).unwrap();
    assert!(!should_show_whats_new(&store, "1.6.2", true).unwrap());
}
