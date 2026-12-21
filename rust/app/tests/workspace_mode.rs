use scoria::workspace_mode;
use serde_json::{Value, json};
use workspace_mode::{Mode, SplitMemory, Switch, Workspace, is_plain, memory_enabled, new_folder};
fn reference() -> Value {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new("node")
        .arg(root.join("rust/scripts/record-workspace-mode.cjs"))
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn saved_record_kind_overrides_navigation_for_plain_and_agent_tools_as_actual_source() {
    for case in reference()["classify"].as_array().unwrap() {
        let mode = Mode::from_saved(case["mode"].as_str());
        let record = (!case["record"].is_null()).then(|| case["record"]["kind"].as_str());
        let plain = is_plain(record, mode);
        assert_eq!(plain, case["plain"].as_bool().unwrap());
        assert_eq!(!plain, case["agent"].as_bool().unwrap());
    }
    assert_eq!(Mode::from_saved(Some("invalid")), Mode::Scoria);
    assert_eq!(Mode::Chat.view(), "consumer");
    assert_eq!(Mode::Scoria.view(), "chats");
    assert_eq!(Mode::Scoria.saved(), "ghost");
}
#[test]
fn navigation_remembers_each_kind_restores_or_opens_a_draft_like_actual_source() {
    let mut state = Workspace::default();
    for case in reference()["transitions"].as_array().unwrap() {
        let next = Mode::from_saved(case["next"].as_str());
        let action = state.switch(next, case["active"].as_str(), |id| match id {
            "agent" => Some(Mode::Scoria),
            "plain" => Some(Mode::Chat),
            _ => None,
        });
        let calls = match action {
            Switch::Unchanged => json!([]),
            Switch::Restore(id) => json!([["open", id]]),
            Switch::NewDraft => json!([["new"]]),
        };
        assert_eq!(calls, case["calls"]);
        assert_eq!(state.mode, next);
    }
    let mut state = Workspace::new(Mode::Scoria);
    assert!(state.follow(Some("chat"), Some("agent")));
    assert_eq!(state.mode, Mode::Chat);
    assert!(!state.follow(Some("chat"), Some("plain")));
    assert_eq!(
        state.switch(Mode::Scoria, Some("plain"), |_| None),
        Switch::NewDraft,
        "gone records cannot be restored"
    );
}
#[test]
fn plain_and_temporary_new_chats_ignore_project_folder_and_persist_source_kind() {
    for case in reference()["temporaryDrafts"].as_array().unwrap() {
        let mode = Mode::from_saved(case["mode"].as_str());
        assert_eq!(mode.new_kind().unwrap_or_default(), case["kind"]);
        assert_eq!(is_plain(None, mode), case["plain"]);
        assert_eq!(!is_plain(None, mode), case["agent"]);
        assert_eq!(case["folder"], Value::Null);
        assert_eq!(case["temporary"], true);
        assert_eq!(new_folder(mode, true, "/owned/project"), "");
    }
    for case in reference()["created"].as_array().unwrap() {
        let mode = Mode::for_kind(case["kind"].as_str());
        assert_eq!(mode.new_kind(), case["record"]["kind"].as_str());
        let folder = new_folder(mode, case["temporary"].as_bool().unwrap(), "/owned/project");
        let resolved = if folder.is_empty() {
            "/owned/chats"
        } else {
            folder
        };
        assert_eq!(resolved, case["record"]["folder"]);
        if case["temporary"] == true {
            assert_eq!(case["record"]["memoryOff"], true);
        }
    }
}
#[test]
fn source_temporary_and_per_chat_memory_off_guards_prevent_global_memory_exposure() {
    for case in reference()["memory"].as_array().unwrap() {
        assert_eq!(
            memory_enabled(
                case["global"].as_bool().unwrap(),
                case["temporary"].as_bool().unwrap(),
                workspace_mode::memory_off(Some(&case["memoryOff"]))
            ),
            case["enabled"].as_bool().unwrap()
        );
    }
}

#[test]
fn workspace_drafts_preserve_unknown_fields_and_seal_protected_text_and_attachments() {
    let root = scoria::chat_export::PrivateProfile::new().unwrap();
    let store = scoria::store::Store::new(root.path().join("store"));
    let key = scoria::crypto::SecretKey::random();
    for protected in [false, true] {
        let id = if protected {
            "sealed-draft"
        } else {
            "plain-draft"
        };
        let original = json!({"version":1,"text":"old","future":{"keep":true}});
        store
            .write(
                &format!("drafts/{id}"),
                &if protected {
                    json!({"version":1,"sealed":key.seal(&original).unwrap()})
                } else {
                    original
                },
            )
            .unwrap();
        let mut draft = workspace_mode::Draft {
            text: "Private composer 火🦀".into(),
            attachments: vec![scoria::attachments::Attachment {
                name: "photo.png".into(),
                image: true,
                url: "data:image/png;base64,AA==".into(),
                ..Default::default()
            }],
        };
        draft.attachments[0].extra.insert(
            "opaqueProviderData".into(),
            json!({"signature":"keep-exact"}),
        );
        workspace_mode::save_draft(&store, id, protected.then_some(&key), protected, &draft)
            .unwrap();
        let loaded =
            workspace_mode::load_draft(&store, id, protected.then_some(&key), protected).unwrap();
        assert_eq!(loaded.text, draft.text);
        assert_eq!(loaded.attachments[0].url, draft.attachments[0].url);
        assert_eq!(loaded.attachments[0].extra, draft.attachments[0].extra);
        let stored = store.read(&format!("drafts/{id}")).unwrap().unwrap();
        let clear = if protected {
            assert!(!stored.to_string().contains("Private composer"));
            key.open(&serde_json::from_value(stored["sealed"].clone()).unwrap())
                .unwrap()
        } else {
            stored
        };
        assert_eq!(clear["future"], json!({"keep":true}));
        if protected {
            assert!(workspace_mode::load_draft(&store, id, None, true).is_err());
            let before = store.read(&format!("drafts/{id}")).unwrap();
            assert!(workspace_mode::save_draft(&store, id, None, true, &draft).is_err());
            assert_eq!(store.read(&format!("drafts/{id}")).unwrap(), before);
        }
    }
}

#[test]
fn text_autosave_keeps_source_memory_only_files_and_opaque_existing_snapshots() {
    let root = scoria::chat_export::PrivateProfile::new().unwrap();
    let store = scoria::store::Store::new(root.path().join("store"));
    workspace_mode::save_text_draft(&store, "new", None, false, "typed").unwrap();
    let body = store.read("drafts/new").unwrap().unwrap();
    assert_eq!(body["text"], "typed");
    assert!(body.get("nativeAttachments").is_none());
    let original =
        json!({"text":"old","nativeAttachments":[],"nativeForkPrompt":{"opaque":true},"future":7});
    store.write("drafts/old", &original).unwrap();
    workspace_mode::save_text_draft(&store, "old", None, false, "updated").unwrap();
    let mut expected = original;
    expected["text"] = json!("updated");
    assert_eq!(store.read("drafts/old").unwrap().unwrap(), expected);
    store
        .write(
            "drafts/bad",
            &json!({"nativeAttachments":"malformed","text":"original"}),
        )
        .unwrap();
    let before = store.read("drafts/bad").unwrap();
    assert!(workspace_mode::save_text_draft(&store, "bad", None, false, "new").is_err());
    assert_eq!(store.read("drafts/bad").unwrap(), before);
}

#[test]
fn split_memory_restores_only_open_existing_secondary_chat() {
    let memory = SplitMemory {
        open: true,
        chat: Some("plain-b".into()),
        ratio: Some(0.62),
    };
    assert_eq!(
        memory.restore_chat(|id| id == "plain-b", Some("plain-a")),
        Some("plain-b".into())
    );
    assert_eq!(memory.restore_chat(|_| true, Some("plain-b")), None);
    assert_eq!(memory.restore_chat(|_| false, None), None);
    let closed = SplitMemory {
        open: false,
        chat: Some("plain-b".into()),
        ratio: Some(0.4),
    };
    assert_eq!(closed.restore_chat(|_| true, None), None);
}

#[test]
fn split_pairs_clean_set_remove_and_prune_like_source() {
    use workspace_mode::{
        SplitPair, clean_pairs, pair_for, prune_pairs, remove_pair_for, set_pair,
    };
    let cleaned = clean_pairs(vec![
        SplitPair {
            left: "a".into(),
            right: "a".into(),
            ratio: 0.5,
        },
        SplitPair {
            left: "a".into(),
            right: "b".into(),
            ratio: 2.0,
        },
        SplitPair {
            left: "b".into(),
            right: "c".into(),
            ratio: 0.5,
        },
        SplitPair {
            left: "d".into(),
            right: "e".into(),
            ratio: -1.0,
        },
    ]);
    assert_eq!(
        cleaned,
        vec![
            SplitPair {
                left: "a".into(),
                right: "b".into(),
                ratio: 1.0
            },
            SplitPair {
                left: "d".into(),
                right: "e".into(),
                ratio: 0.0
            },
        ]
    );
    let mut pairs = cleaned;
    assert_eq!(set_pair(&mut pairs, "c", "b", 0.7).unwrap().ratio, 0.7);
    assert_eq!(pair_for(&pairs, "a"), None, "re-pairing drops the old pair");
    assert_eq!(pair_for(&pairs, "b").unwrap().left, "c");
    assert_eq!(set_pair(&mut pairs, "c", "c", 0.5), None);
    assert!(remove_pair_for(&mut pairs, "c"));
    assert!(!remove_pair_for(&mut pairs, "c"));
    assert!(prune_pairs(&mut pairs, |id| id == "d"));
    assert!(pairs.is_empty());
}
