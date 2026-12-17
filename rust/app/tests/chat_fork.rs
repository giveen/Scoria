use chat_fork::{ForkRequest, Repository, execute, take};
use scoria::chat_fork;
use scoria::{
    chat_export::PrivateProfile,
    crypto::SecretKey,
    model::{Chat, Conversation},
};
use serde_json::{Value, json};
use std::{cell::RefCell, collections::BTreeMap, fs};

#[derive(Default)]
struct Repo {
    data: RefCell<BTreeMap<String, Value>>,
    fail: RefCell<Option<String>>,
    after_publish: bool,
    fail_index_cleanup: bool,
}
impl Repository for Repo {
    fn read(&self, key: &str) -> anyhow::Result<Option<Value>> {
        Ok(self.data.borrow().get(key).cloned())
    }
    fn write(&self, key: &str, value: &Value) -> anyhow::Result<()> {
        if key == "index" && self.fail_index_cleanup && self.fail.borrow().is_none() {
            anyhow::bail!("index rollback write refused")
        }
        if self.fail.borrow().as_deref() == Some(key) {
            self.fail.borrow_mut().take();
            if self.after_publish {
                self.data.borrow_mut().insert(key.into(), value.clone());
            }
            anyhow::bail!("injected write failure: {key}");
        }
        self.data.borrow_mut().insert(key.into(), value.clone());
        Ok(())
    }
    fn remove(&self, key: &str) -> anyhow::Result<()> {
        self.data.borrow_mut().remove(key);
        Ok(())
    }
}
fn picture_key() -> SecretKey {
    SecretKey::from_base64(&base64::Engine::encode(
        &base64::engine::general_purpose::STANDARD,
        [7u8; 32],
    ))
    .unwrap()
}
fn fixture(key: Option<&SecretKey>) -> (Repo, Chat, Conversation) {
    let mut chat = Chat {
        id: "origin".into(),
        title: "Original".into(),
        folder: "/owned/workspace".into(),
        space: Some("shared-space".into()),
        ..Default::default()
    };
    chat.extra.extend([
        ("model".into(), json!("model-a")),
        ("nativeProvider".into(), json!("custom")),
        ("session".into(), json!("cache-root")),
        ("agySessionId".into(), json!("must-not-reuse-live-session")),
    ]);
    if let Some(key) = key {
        chat.extra.insert("lock".into(),json!({"salt":"original-salt","iterations":310000,"title":key.seal(&json!({"title":"Original"})).unwrap(),"pictures":key.seal(&json!({"key":picture_key().to_base64().as_str()})).unwrap()}));
        chat.title.clear();
    }
    let body = Conversation {
        version: 1,
        messages: vec![
            json!({"role":"user","text":"Question","attachments":[{"name":"source.pdf","unknown":"keep"}],"native":[{"signature":"opaque"}],"at":9}),
            json!({"role":"assistant","content":"Picture ![original](ogpic://chat/origin/0123456789abcdef0123.webp)","steps":[{"role":"assistant","native":[{"signature":"signed-block"}]}]}),
            json!({"role":"user","text":"Later"}),
        ],
        tokens: 99,
        ..Default::default()
    };
    let repo = Repo::default();
    repo.write(
        "index",
        &json!({"version":1,"chats":[chat],"unknownLibrary":{"keep":true}}),
    )
    .unwrap();
    for (kind, value) in [
        (
            "notes",
            json!({"version":1,"items":[{"html":"<b>Rich note</b>","custom":"keep"}],"next":3}),
        ),
        (
            "mini",
            json!({"messages":[{"role":"assistant","content":"side answer","native":{"keep":true}}],"tokens":12,"seen":4,"speed":"fast","custom":"keep"}),
        ),
        (
            "record",
            json!({"version":1,"text":"record body","opaque":"keep"}),
        ),
    ] {
        repo.write(
            &format!("{kind}/origin"),
            &if let Some(key) = key {
                json!({"version":1,"sealed":key.seal(&value).unwrap()})
            } else {
                value
            },
        )
        .unwrap();
    }
    (repo, chat, body)
}
fn media(profile: &std::path::Path, bytes: &[u8]) {
    fs::create_dir_all(profile.join("pictures/origin")).unwrap();
    fs::write(
        profile.join("pictures/origin/0123456789abcdef0123.webp"),
        bytes,
    )
    .unwrap();
}

#[test]
fn production_store_transaction_publishes_protected_and_plain_forks_and_restores_pending_prompts() {
    for protected in [false, true] {
        let root = PrivateProfile::new().unwrap();
        let store = scoria::store::Store::new(root.path().join("store"));
        let secret = SecretKey::random();
        let key = protected.then_some(&secret);
        let (repo, source, conversation) = fixture(key);
        for (name, value) in repo.data.borrow().iter() {
            store.write(name, value).unwrap();
        }
        store
            .write("chats/origin", &json!({"sourceUntouched":true}))
            .unwrap();
        let fork = chat_fork::fork(
            &store,
            ForkRequest {
                profile: root.path(),
                source: &source,
                conversation: &conversation,
                title: "Original",
                key,
                id: "actual-fork",
                selected: 0,
                now: 55,
            },
        )
        .unwrap();
        assert_eq!(fork.chat.id, "actual-fork");
        assert!(
            store.read("index").unwrap().unwrap()["chats"]
                .as_array()
                .unwrap()
                .iter()
                .any(|chat| chat["id"] == "actual-fork")
        );
        assert_eq!(
            store.read("chats/origin").unwrap().unwrap(),
            json!({"sourceUntouched":true})
        );
        let pending = chat_fork::load_pending_prompt(&store, "actual-fork", key)
            .unwrap()
            .unwrap();
        assert_eq!(pending.entry, conversation.messages[0]);
        let mut changed = pending.entry.clone();
        changed["opaqueUserChoice"] = json!({"keep":true});
        chat_fork::update_pending_prompt(&store, "actual-fork", &pending.entry, &changed, key)
            .unwrap();
        assert!(
            chat_fork::update_pending_prompt(&store, "actual-fork", &pending.entry, &changed, key)
                .is_err()
        );
        let pending = chat_fork::load_pending_prompt(&store, "actual-fork", key)
            .unwrap()
            .unwrap();
        assert_eq!(pending.entry, changed);
        chat_fork::acknowledge_prompt(&store, "actual-fork", &pending, key).unwrap();
        assert!(
            chat_fork::load_pending_prompt(&store, "actual-fork", key)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn whole_chat_fork_retains_a_last_user_question_instead_of_moving_it_to_the_composer() {
    let messages = vec![
        json!({"role":"user","text":"first"}),
        json!({"role":"assistant","content":"answer"}),
        json!({"role":"user","text":"last"}),
    ];
    let (taken, prompt, full) = take(&messages, messages.len(), "source", "Title", 123).unwrap();
    assert!(prompt.is_none());
    assert!(full);
    assert_eq!(taken.len(), 4);
    assert_eq!(taken[2]["text"], "last");
    assert_eq!(taken[3]["role"], "fork");
    assert!(take(&[], 0, "source", "Title", 123).is_err());
}

#[test]
fn pending_user_image_urls_get_independent_media_and_preserve_opaque_provider_parts() {
    let root = PrivateProfile::new().unwrap();
    let (repo, source, mut conversation) = fixture(None);
    let url = "ogpic://chat/origin/0123456789abcdef0123.webp";
    conversation.messages[0]["content"] = json!([{"type":"image_url","image_url":{"url":url}},{"type":"provider_opaque","signature":url}]);
    media(root.path(), b"independent bytes");
    let fork = execute(
        &repo,
        ForkRequest {
            profile: root.path(),
            source: &source,
            conversation: &conversation,
            title: "Original",
            key: None,
            id: "image-prompt",
            selected: 0,
            now: 123,
        },
    )
    .unwrap();
    let prompt = fork.prompt.unwrap();
    assert_eq!(
        prompt["content"][0]["image_url"]["url"],
        "ogpic://chat/image-prompt/0123456789abcdef0123.webp"
    );
    assert_eq!(prompt["content"][1]["signature"], url);
    assert_eq!(
        fs::read(
            root.path()
                .join("pictures/image-prompt/0123456789abcdef0123.webp")
        )
        .unwrap(),
        b"independent bytes"
    );
}

#[test]
fn native_generated_image_supplements_stay_in_the_assistant_turn_and_copy_owned_urls() {
    let root = PrivateProfile::new().unwrap();
    let (repo, source, mut conversation) = fixture(None);
    media(root.path(), b"native-generated");
    conversation.messages = vec![
        json!({"role":"user","text":"Question"}),
        json!({"role":"assistant","content":"Making image"}),
        json!({"role":"user","content":[],"nativeGeneratedImages":[{"url":"ogpic://chat/origin/0123456789abcdef0123.webp","opaque":"keep"}]}),
        json!({"role":"assistant","content":"Done"}),
        json!({"role":"user","text":"Next"}),
    ];
    let fork = execute(
        &repo,
        ForkRequest {
            profile: root.path(),
            source: &source,
            conversation: &conversation,
            title: "Original",
            key: None,
            id: "native-generated",
            selected: 1,
            now: 1,
        },
    )
    .unwrap();
    assert_eq!(fork.conversation.messages.len(), 5);
    assert!(fork.prompt.is_none());
    assert_eq!(
        fork.conversation.messages[2]["nativeGeneratedImages"][0],
        json!({"url":"ogpic://chat/native-generated/0123456789abcdef0123.webp","opaque":"keep"})
    );
    let (_, prompt, _) = take(&conversation.messages, 2, "origin", "Original", 1).unwrap();
    assert!(prompt.is_none());
}

#[test]
fn fork_copies_complete_source_stores_and_media_without_losing_native_blocks() {
    let temp = PrivateProfile::new().unwrap();
    media(temp.path(), b"opaque-picture-bytes");
    let (repo, source, body) = fixture(None);
    let before = repo.data.borrow().clone();
    let made = execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "Original",
            key: None,
            id: "fork-copy",
            selected: 1,
            now: 123,
        },
    )
    .unwrap();
    assert_eq!(made.title, "Original");
    assert_eq!(made.chat.space, source.space);
    assert_eq!(made.chat.folder, source.folder);
    assert_eq!(made.chat.extra["session"], "cache-root");
    assert_eq!(made.chat.extra["nativeProvider"], "custom");
    assert!(!made.chat.extra.contains_key("agySessionId"));
    assert_eq!(
        made.conversation.messages[0]["native"],
        body.messages[0]["native"]
    );
    assert_eq!(
        made.conversation.messages[0]["attachments"],
        body.messages[0]["attachments"]
    );
    assert_eq!(
        made.conversation.messages[1]["steps"],
        body.messages[1]["steps"]
    );
    assert!(
        made.conversation.messages[1]["content"]
            .as_str()
            .unwrap()
            .contains("ogpic://chat/fork-copy/")
    );
    assert_eq!(made.conversation.messages[2]["role"], "fork");
    assert!(made.prompt.is_none());
    for key in ["notes/origin", "mini/origin", "record/origin"] {
        assert_eq!(repo.read(key).unwrap().as_ref(), before.get(key));
    }
    assert_eq!(
        repo.read("mini/fork-copy").unwrap().unwrap()["messages"][0]["forked"],
        true
    );
    assert_eq!(
        repo.read("record/fork-copy").unwrap().unwrap()["opaque"],
        "keep"
    );
    assert_eq!(
        fs::read(
            temp.path()
                .join("pictures/fork-copy/0123456789abcdef0123.webp")
        )
        .unwrap(),
        b"opaque-picture-bytes"
    );
    fs::remove_dir_all(temp.path().join("pictures/origin")).unwrap();
    assert!(
        temp.path()
            .join("pictures/fork-copy/0123456789abcdef0123.webp")
            .is_file()
    );
}

#[test]
fn protected_forks_reseal_all_side_stores_and_retain_same_picture_key_envelope() {
    let temp = PrivateProfile::new().unwrap();
    let key = SecretKey::random();
    let picture_key = picture_key();
    let picture = picture_key.seal_media(b"image bytes").unwrap();
    media(temp.path(), &picture);
    let (repo, source, body) = fixture(Some(&key));
    let made = execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "Original",
            key: Some(&key),
            id: "sealed-fork",
            selected: 1,
            now: 123,
        },
    )
    .unwrap();
    assert!(made.chat.title.is_empty());
    assert_eq!(
        made.chat.extra["lock"]["pictures"],
        source.extra["lock"]["pictures"]
    );
    for kind in ["chats", "notes", "mini", "record"] {
        let value = repo.read(&format!("{kind}/sealed-fork")).unwrap().unwrap();
        assert!(value.get("sealed").is_some());
        let clear = key
            .open(&serde_json::from_value(value["sealed"].clone()).unwrap())
            .unwrap();
        assert!(clear.is_object());
        assert!(!value.to_string().contains("Rich note"));
    }
    assert_eq!(
        fs::read(
            temp.path()
                .join("pictures/sealed-fork/0123456789abcdef0123.webp")
        )
        .unwrap(),
        picture
    );
    let envelope = key
        .open(&serde_json::from_value(made.chat.extra["lock"]["pictures"].clone()).unwrap())
        .unwrap();
    let restored = SecretKey::from_base64(envelope["key"].as_str().unwrap()).unwrap();
    let bytes = fs::read(
        temp.path()
            .join("pictures/sealed-fork/0123456789abcdef0123.webp"),
    )
    .unwrap();
    assert_eq!(&*restored.open_media(&bytes).unwrap(), b"image bytes");
}

#[test]
fn every_write_failure_rolls_back_fresh_stores_media_and_even_postpublication_index() {
    for fail in [
        "chats/failed-fork",
        "notes/failed-fork",
        "mini/failed-fork",
        "record/failed-fork",
        "index",
    ] {
        for after_publish in [false, true] {
            let temp = PrivateProfile::new().unwrap();
            media(temp.path(), b"picture");
            let (mut repo, source, body) = fixture(None);
            let before = repo.data.borrow().clone();
            repo.after_publish = after_publish;
            *repo.fail.borrow_mut() = Some(fail.into());
            assert!(
                execute(
                    &repo,
                    ForkRequest {
                        profile: temp.path(),
                        source: &source,
                        conversation: &body,
                        title: "Original",
                        key: None,
                        id: "failed-fork",
                        selected: 1,
                        now: 123
                    }
                )
                .is_err()
            );
            assert_eq!(
                *repo.data.borrow(),
                before,
                "failure at {fail}, after_publish {after_publish}"
            );
            assert!(!temp.path().join("pictures/failed-fork").exists());
        }
    }
}

#[test]
fn locked_corrupt_side_data_and_missing_media_never_publish_partial_plaintext_forks() {
    let temp = PrivateProfile::new().unwrap();
    let key = SecretKey::random();
    let (repo, source, body) = fixture(Some(&key));
    let before = repo.data.borrow().clone();
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: None,
                id: "locked-fork",
                selected: 1,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: Some(&key),
                id: "missing-media",
                selected: 1,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
    media(temp.path(), b"picture");
    repo.write("notes/origin", &json!({"sealed":{"iv":"bad","data":"bad"}}))
        .unwrap();
    let before = repo.data.borrow().clone();
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: Some(&key),
                id: "corrupt-fork",
                selected: 1,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
    assert!(!temp.path().join("pictures/corrupt-fork").exists());
}

#[test]
fn failed_index_rollback_retains_complete_published_data_instead_of_a_broken_chat() {
    let temp = PrivateProfile::new().unwrap();
    media(temp.path(), b"picture");
    let (mut repo, source, body) = fixture(None);
    repo.after_publish = true;
    repo.fail_index_cleanup = true;
    *repo.fail.borrow_mut() = Some("index".into());
    let error = execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "Original",
            key: None,
            id: "retained-fork",
            selected: 1,
            now: 123,
        },
    )
    .err()
    .unwrap();
    assert!(error.to_string().contains("backing data retained"));
    assert!(
        repo.read("index").unwrap().unwrap()["chats"]
            .as_array()
            .unwrap()
            .iter()
            .any(|chat| chat["id"] == "retained-fork")
    );
    for kind in ["chats", "notes", "mini", "record"] {
        assert!(
            repo.read(&format!("{kind}/retained-fork"))
                .unwrap()
                .is_some()
        );
    }
    assert!(
        temp.path()
            .join("pictures/retained-fork/0123456789abcdef0123.webp")
            .is_file()
    );
}

#[test]
fn user_fork_prefills_original_prompt_and_collapses_trailing_fork_marker() {
    let messages = vec![
        json!({"role":"user","text":"first"}),
        json!({"role":"assistant","content":"answer"}),
        json!({"role":"fork","from":"older"}),
        json!({"role":"user","text":"draft","attachments":[{"image":true,"url":"data:image/webp;base64,AA=="}]}),
    ];
    let (taken, prompt, full) = take(&messages, 3, "origin", "Original", 4).unwrap();
    assert!(!full);
    assert_eq!(taken.len(), 3);
    assert_eq!(taken[2]["from"], "origin");
    assert_eq!(prompt, Some(messages[3].clone()));
    assert_eq!(messages[2]["from"], "older");
}

#[test]
fn fork_records_transcript_side_stores_and_picture_rewrites_match_actual_original_method() {
    let temp = PrivateProfile::new().unwrap();
    media(temp.path(), b"picture");
    let (repo, source, body) = fixture(None);
    let (messages, _, _) = take(&body.messages, 1, "origin", "Original", 123).unwrap();
    let input = json!({"id":"source-reference-fork","now":123,"chat":source,"title":"Original","messages":messages,"tokens":42,"notes":repo.read("notes/origin").unwrap().unwrap(),"mini":repo.read("mini/origin").unwrap().unwrap(),"record":repo.read("record/origin").unwrap().unwrap()});
    let input_path = temp.path().join("source-input.json");
    fs::write(&input_path, serde_json::to_vec(&input).unwrap()).unwrap();
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new("node")
        .arg(root.join("rust/scripts/record-chat-fork.cjs"))
        .arg(&root)
        .arg(&input_path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reference: Value = serde_json::from_slice(&output.stdout).unwrap();
    let made = execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "Original",
            key: None,
            id: "source-reference-fork",
            selected: 1,
            now: 123,
        },
    )
    .unwrap();
    let chat = serde_json::to_value(&made.chat).unwrap();
    for field in [
        "id", "title", "folder", "space", "created", "updated", "pinned", "named", "fork",
        "session", "model",
    ] {
        assert_eq!(chat[field], reference["chat"][field], "{field}");
    }
    assert_eq!(
        json!(made.conversation.messages),
        reference["writes"]["chats/source-reference-fork"]["messages"]
    );
    assert_eq!(
        repo.read("notes/source-reference-fork").unwrap().unwrap()["items"],
        reference["writes"]["notes/source-reference-fork"]["items"]
    );
    let mini = repo.read("mini/source-reference-fork").unwrap().unwrap();
    for field in ["messages", "tokens", "seen", "speed"] {
        assert_eq!(
            mini[field],
            reference["writes"]["mini/source-reference-fork"][field]
        );
    }
    assert_eq!(
        reference["copies"],
        json!([["origin", "source-reference-fork"]])
    );
}

#[test]
fn partial_picture_stores_and_changed_source_metadata_are_rejected_before_publication() {
    let temp = PrivateProfile::new().unwrap();
    media(temp.path(), b"picture");
    let (repo, source, body) = fixture(None);
    let before = repo.data.borrow().clone();
    fs::rename(
        temp.path()
            .join("pictures/origin/0123456789abcdef0123.webp"),
        temp.path()
            .join("pictures/origin/aaaaaaaaaaaaaaaaaaaa.webp"),
    )
    .unwrap();
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: None,
                id: "partial-pictures",
                selected: 1,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
    assert!(!temp.path().join("pictures/partial-pictures").exists());
    let mut index = repo.read("index").unwrap().unwrap();
    index["chats"][0]["folder"] = json!("/changed/elsewhere");
    repo.write("index", &index).unwrap();
    let before = repo.data.borrow().clone();
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: None,
                id: "stale-source",
                selected: 1,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
}

#[cfg(unix)]
#[test]
fn picture_symlinks_never_copy_another_file_into_a_fork() {
    let temp = PrivateProfile::new().unwrap();
    media(temp.path(), b"picture");
    let (repo, source, body) = fixture(None);
    let before = repo.data.borrow().clone();
    let name = temp
        .path()
        .join("pictures/origin/0123456789abcdef0123.webp");
    fs::remove_file(&name).unwrap();
    let outside = temp.path().join("not-a-picture-store-file");
    fs::write(&outside, b"private unrelated bytes").unwrap();
    std::os::unix::fs::symlink(&outside, &name).unwrap();
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: None,
                id: "symlink-fork",
                selected: 1,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
    assert!(!temp.path().join("pictures/symlink-fork").exists());
}

#[test]
fn empty_titles_use_localized_new_chat_but_preserve_empty_origin_marker_title() {
    let temp = PrivateProfile::new().unwrap();
    let (repo, mut source, mut body) = fixture(None);
    source.title.clear();
    repo.write("index", &json!({"version":1,"chats":[source]}))
        .unwrap();
    repo.write("native-preferences", &json!({"language":"it"}))
        .unwrap();
    body.messages[1]["content"] = json!("No stored picture");
    let made = execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "",
            key: None,
            id: "untitled-fork",
            selected: 1,
            now: 123,
        },
    )
    .unwrap();
    assert_eq!(
        made.title,
        scoria::localization::Localizer::new("it")
            .unwrap()
            .t("chat.new")
    );
    assert_eq!(made.chat.title, made.title);
    assert_eq!(made.conversation.messages.last().unwrap()["title"], "");
}

#[test]
fn wrong_keys_cannot_publish_a_fork_even_when_no_encrypted_side_store_exists() {
    let temp = PrivateProfile::new().unwrap();
    let key = SecretKey::random();
    let wrong = SecretKey::random();
    let (repo, source, mut body) = fixture(Some(&key));
    for kind in ["notes", "mini", "record"] {
        repo.remove(&format!("{kind}/origin")).unwrap();
    }
    body.messages[1]["content"] = json!("No media");
    let before = repo.data.borrow().clone();
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: Some(&wrong),
                id: "wrong-key-fork",
                selected: 1,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
}

#[test]
fn image_only_user_forks_persist_the_complete_prompt_sealed_for_delayed_open() {
    let temp = PrivateProfile::new().unwrap();
    let key = SecretKey::random();
    let (repo, source, mut body) = fixture(Some(&key));
    body.messages[0] = json!({"role":"user","text":"","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}],"attachments":[{"name":"photo.png","image":true,"custom":"preserve"}],"native":[{"signature":"opaque-user-block"}],"at":5});
    let made = execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "Original",
            key: Some(&key),
            id: "image-only-fork",
            selected: 0,
            now: 123,
        },
    )
    .unwrap();
    let stored = repo.read("drafts/image-only-fork").unwrap().unwrap();
    assert!(!stored.to_string().contains("data:image"));
    assert!(!stored.to_string().contains("opaque-user-block"));
    let draft = key
        .open(&serde_json::from_value(stored["sealed"].clone()).unwrap())
        .unwrap();
    assert_eq!(draft["nativeForkPrompt"], body.messages[0]);
    assert_eq!(draft["text"], "");
    assert_eq!(made.prompt, Some(body.messages[0].clone()));
}

#[test]
fn fork_prompt_save_failure_rolls_back_without_losing_original_question() {
    let temp = PrivateProfile::new().unwrap();
    let (repo, source, body) = fixture(None);
    let before = repo.data.borrow().clone();
    *repo.fail.borrow_mut() = Some("drafts/failed-user-fork".into());
    assert!(
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: None,
                id: "failed-user-fork",
                selected: 0,
                now: 123
            }
        )
        .is_err()
    );
    assert_eq!(*repo.data.borrow(), before);
}

#[test]
fn acknowledging_an_opened_prompt_preserves_unknown_draft_fields_and_rolls_back_save_errors() {
    for after_publish in [false, true] {
        let temp = PrivateProfile::new().unwrap();
        let (mut repo, source, body) = fixture(None);
        execute(
            &repo,
            ForkRequest {
                profile: temp.path(),
                source: &source,
                conversation: &body,
                title: "Original",
                key: None,
                id: "pending-fork",
                selected: 0,
                now: 123,
            },
        )
        .unwrap();
        let mut draft = repo.read("drafts/pending-fork").unwrap().unwrap();
        draft["future"] = json!({"keep":true});
        repo.write("drafts/pending-fork", &draft).unwrap();
        let pending = chat_fork::load_prompt(&repo, "pending-fork", None)
            .unwrap()
            .unwrap();
        assert_eq!(pending.text, "Question");
        assert_eq!(pending.entry, body.messages[0]);
        repo.after_publish = after_publish;
        *repo.fail.borrow_mut() = Some("drafts/pending-fork".into());
        assert!(chat_fork::ack_prompt(&repo, "pending-fork", &pending, None).is_err());
        assert_eq!(repo.read("drafts/pending-fork").unwrap().unwrap(), draft);
        chat_fork::ack_prompt(&repo, "pending-fork", &pending, None).unwrap();
        let saved = repo.read("drafts/pending-fork").unwrap().unwrap();
        assert!(saved.get("nativeForkPrompt").is_none());
        assert_eq!(saved["text"], "Question");
        assert_eq!(saved["future"], draft["future"]);
    }
}

#[test]
fn changed_or_locked_pending_prompts_cannot_be_acknowledged() {
    let temp = PrivateProfile::new().unwrap();
    let key = SecretKey::random();
    let (repo, source, body) = fixture(Some(&key));
    execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "Original",
            key: Some(&key),
            id: "pending-sealed",
            selected: 0,
            now: 123,
        },
    )
    .unwrap();
    assert!(chat_fork::load_prompt(&repo, "pending-sealed", None).is_err());
    let pending = chat_fork::load_prompt(&repo, "pending-sealed", Some(&key))
        .unwrap()
        .unwrap();
    let before = repo.read("drafts/pending-sealed").unwrap().unwrap();
    repo.write("drafts/pending-sealed",&json!({"version":1,"sealed":key.seal(&json!({"text":"newer draft","nativeForkPrompt":body.messages[0],"future":true})).unwrap()})).unwrap();
    let changed = repo.read("drafts/pending-sealed").unwrap().unwrap();
    assert_ne!(before, changed);
    assert!(chat_fork::ack_prompt(&repo, "pending-sealed", &pending, Some(&key)).is_err());
    assert_eq!(
        repo.read("drafts/pending-sealed").unwrap().unwrap(),
        changed
    );
}

#[test]
fn comparison_reply_forks_keep_all_responses_and_rewrite_their_picture_urls() {
    let temp = PrivateProfile::new().unwrap();
    media(temp.path(), b"picture");
    let (repo, source, mut body) = fixture(None);
    body.messages[1] = json!({"role":"multi","responses":[{"model":"first","content":"![image](ogpic://chat/origin/0123456789abcdef0123.webp)","native":[{"signature":"opaque-first"}]},{"model":"second","content":"Other response","native":[{"signature":"opaque-second"}]}],"custom":"keep"});
    let made = execute(
        &repo,
        ForkRequest {
            profile: temp.path(),
            source: &source,
            conversation: &body,
            title: "Original",
            key: None,
            id: "comparison-fork",
            selected: 1,
            now: 123,
        },
    )
    .unwrap();
    let reply = &made.conversation.messages[1];
    assert_eq!(reply["role"], "multi");
    assert_eq!(reply["custom"], "keep");
    assert!(
        reply["responses"][0]["content"]
            .as_str()
            .unwrap()
            .contains("ogpic://chat/comparison-fork/")
    );
    for at in 0..2 {
        assert_eq!(
            reply["responses"][at]["native"],
            body.messages[1]["responses"][at]["native"]
        );
    }
    assert_eq!(reply["responses"][1]["content"], "Other response");
}
