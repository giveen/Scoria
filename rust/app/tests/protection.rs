use scoria::{
    crypto::{Sealed, SecretKey},
    protection,
    store::Store,
};
use serde_json::json;
use std::{fs, path::PathBuf};

struct Fixture {
    root: PathBuf,
    store: Store,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-protection-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.join("store"));
        store.write("index",&json!({"version":1,"unknown":"preserve","chats":[{"id":"fixture","title":"PRIVATE_TITLE_FIXTURE","folder":"/workspace","label":"PRIVATE_LABEL_FIXTURE","instructions":"PRIVATE_INSTRUCTION_FIXTURE","preview":{"text":"PRIVATE_PREVIEW_FIXTURE"},"unknownChat":17},{"id":"other-chat","title":"Untouched"}]})).unwrap();
        Self { root, store }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn password_transition_seals_all_side_files_and_media_and_round_trips_unknown_fields() {
    let fixture = Fixture::new();
    let mut originals = Vec::new();
    for kind in [
        "chats",
        "mini",
        "notes",
        "drafts",
        "record",
        "permissions",
        "helpers",
    ] {
        let value = json!({"version":1,"privateText":format!("PRIVATE_{kind}_FIXTURE"),"unknown":{"enabled":true},"messages":[{"role":"user","text":"Private message"}]});
        fixture
            .store
            .write(&format!("{kind}/fixture"), &value)
            .unwrap();
        originals.push((kind, value));
    }
    let directory = fixture.root.join("pictures/fixture");
    fs::create_dir_all(&directory).unwrap();
    let picture = directory.join("abcdef0123456789abcd.jpg");
    let picture_bytes = b"PRIVATE_PICTURE_BYTES_FIXTURE";
    fs::write(&picture, picture_bytes).unwrap();
    let result = protection::protect(
        &fixture.store,
        "fixture",
        "Cafe\u{301} fixture password",
        None,
    )
    .unwrap();
    assert_eq!(result.title, "PRIVATE_TITLE_FIXTURE");
    let sealed_index = fixture.store.read("index").unwrap().unwrap();
    let index_text = sealed_index.to_string();
    for text in [
        "PRIVATE_TITLE_FIXTURE",
        "PRIVATE_LABEL_FIXTURE",
        "PRIVATE_INSTRUCTION_FIXTURE",
        "PRIVATE_PREVIEW_FIXTURE",
    ] {
        assert!(!index_text.contains(text));
    }
    assert_eq!(sealed_index["chats"][1]["title"], "Untouched");
    assert_eq!(sealed_index["unknown"], "preserve");
    for (kind, value) in &originals {
        let sealed = fixture
            .store
            .read(&format!("{kind}/fixture"))
            .unwrap()
            .unwrap();
        assert!(sealed.get("sealed").is_some());
        assert!(!sealed.to_string().contains("PRIVATE_"));
        assert_eq!(
            result
                .key
                .open(&serde_json::from_value::<Sealed>(sealed["sealed"].clone()).unwrap())
                .unwrap(),
            *value
        );
    }
    let lock = &sealed_index["chats"][0]["lock"];
    let key = SecretKey::derive(
        "Café fixture password",
        lock["salt"].as_str().unwrap(),
        lock["iterations"].as_u64().unwrap() as u32,
    )
    .unwrap();
    let raw = key
        .open(&serde_json::from_value::<Sealed>(lock["pictures"].clone()).unwrap())
        .unwrap();
    let picture_key = SecretKey::from_base64(raw["key"].as_str().unwrap()).unwrap();
    let sealed_picture = fs::read(&picture).unwrap();
    assert!(sealed_picture.starts_with(b"OGPS1"));
    assert_eq!(
        picture_key.open_media(&sealed_picture).unwrap().as_slice(),
        picture_bytes
    );
    let index = protection::unprotect(&fixture.store, "fixture", &key, None).unwrap();
    assert!(index["chats"][0].get("lock").is_none());
    assert_eq!(index["chats"][0]["title"], "PRIVATE_TITLE_FIXTURE");
    assert_eq!(index["chats"][0]["label"], "PRIVATE_LABEL_FIXTURE");
    assert_eq!(
        index["chats"][0]["instructions"],
        "PRIVATE_INSTRUCTION_FIXTURE"
    );
    assert_eq!(index["chats"][0]["unknownChat"], 17);
    for (kind, value) in originals {
        assert_eq!(
            fixture
                .store
                .read(&format!("{kind}/fixture"))
                .unwrap()
                .unwrap(),
            value
        );
    }
    assert_eq!(fs::read(picture).unwrap(), picture_bytes);
}

#[test]
fn wrong_key_and_corrupt_side_files_never_partially_remove_protection() {
    let fixture = Fixture::new();
    fixture
        .store
        .write(
            "chats/fixture",
            &json!({"messages":[{"role":"user","content":"Original private text"}],"tokens":12}),
        )
        .unwrap();
    let result = protection::protect(&fixture.store, "fixture", "fixture password", None).unwrap();
    let before = fixture.store.read("index").unwrap();
    let messages = fixture.store.read("chats/fixture").unwrap();
    assert!(protection::unprotect(&fixture.store, "fixture", &SecretKey::random(), None).is_err());
    assert_eq!(fixture.store.read("index").unwrap(), before);
    assert_eq!(fixture.store.read("chats/fixture").unwrap(), messages);
    fixture
        .store
        .write(
            "notes/fixture",
            &json!({"version":1,"sealed":{"iv":"broken","data":"broken"}}),
        )
        .unwrap();
    assert!(protection::unprotect(&fixture.store, "fixture", &result.key, None).is_err());
    assert_eq!(fixture.store.read("index").unwrap(), before);
    assert_eq!(fixture.store.read("chats/fixture").unwrap(), messages);
}

#[test]
fn unfinished_original_transition_accepts_plaintext_side_files_and_loaded_latest_conversation() {
    let fixture = Fixture::new();
    let saved = json!({"messages":[{"role":"user","text":"Older saved draft"}],"tokens":0});
    fixture.store.write("chats/fixture", &saved).unwrap();
    let loaded = json!({"messages":[{"role":"user","text":"Latest in-memory reply"}],"tokens":31});
    let result =
        protection::protect(&fixture.store, "fixture", "fixture password", Some(&loaded)).unwrap();
    fixture
        .store
        .write(
            "notes/fixture",
            &json!({"version":1,"items":[{"text":"Original interrupted transition"}]}),
        )
        .unwrap();
    protection::unprotect(&fixture.store, "fixture", &result.key, None).unwrap();
    let opened = fixture.store.read("chats/fixture").unwrap().unwrap();
    assert_eq!(opened["messages"], loaded["messages"]);
    assert_eq!(opened["tokens"], 31);
    assert_eq!(
        fixture.store.read("notes/fixture").unwrap().unwrap()["items"][0]["text"],
        "Original interrupted transition"
    );
}

#[cfg(unix)]
#[test]
fn symlinked_media_directories_and_files_are_rejected_before_password_metadata_changes() {
    use std::os::unix::fs::symlink;
    let fixture = Fixture::new();
    fixture
        .store
        .write("chats/fixture", &json!({"messages":[],"tokens":0}))
        .unwrap();
    let before = fixture.store.read("index").unwrap();
    let outside = fixture.root.join("outside");
    fs::create_dir(&outside).unwrap();
    let victim = outside.join("abcdef0123456789abcd.jpg");
    fs::write(&victim, b"outside unchanged").unwrap();
    symlink(&outside, fixture.root.join("pictures")).unwrap();
    assert!(protection::protect(&fixture.store, "fixture", "fixture password", None).is_err());
    assert_eq!(fixture.store.read("index").unwrap(), before);
    assert_eq!(fs::read(&victim).unwrap(), b"outside unchanged");
    fs::remove_file(fixture.root.join("pictures")).unwrap();
    fs::create_dir_all(fixture.root.join("pictures/fixture")).unwrap();
    symlink(
        &victim,
        fixture
            .root
            .join("pictures/fixture/abcdef0123456789abcd.jpg"),
    )
    .unwrap();
    assert!(protection::protect(&fixture.store, "fixture", "fixture password", None).is_err());
    assert_eq!(fixture.store.read("index").unwrap(), before);
    assert_eq!(fs::read(victim).unwrap(), b"outside unchanged");
}
