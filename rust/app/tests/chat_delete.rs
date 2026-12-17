use scoria::{
    model::{Library, delete_permanently},
    store::Store,
};
use serde_json::json;
struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-delete-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn releasing_a_chat_keeps_agent_files_and_refuses_unowned_paths() {
    use scoria::model::{Chat, release_chat_folder};
    let temp = Temp::new();
    let home = temp.0.join("Chats");
    std::fs::create_dir_all(home.join("empty")).unwrap();
    let mut chat = Chat {
        folder: home.to_string_lossy().into(),
        space: Some("empty".into()),
        ..Default::default()
    };
    assert!(release_chat_folder(&chat, &home));
    std::fs::create_dir(home.join("work")).unwrap();
    std::fs::write(
        home.join("work/user.txt"),
        "Agent output belongs to the user",
    )
    .unwrap();
    chat.space = Some("work".into());
    assert!(!release_chat_folder(&chat, &home));
    assert!(home.join("work/user.txt").exists());
    chat.space = Some("../outside".into());
    std::fs::create_dir(temp.0.join("outside")).unwrap();
    assert!(!release_chat_folder(&chat, &home));
    assert!(temp.0.join("outside").exists());
    chat.space = None;
    assert!(!release_chat_folder(&chat, &home));
}

#[test]
fn permanent_delete_removes_all_source_stores_and_preserves_current_index() {
    let temp = Temp::new();
    let store = Store::new(temp.0.join("store"));
    let mut library = Library::default();
    let id = library.create("delete me", false, "/owned");
    let keep = library.create("keep me", false, "/owned");
    let pictures = temp.0.join("pictures").join(&id);
    std::fs::create_dir_all(pictures.join("nested")).unwrap();
    std::fs::write(
        pictures.join("nested/opaque.webp"),
        b"OGPS1 encrypted fixture",
    )
    .unwrap();
    library.save(&store).unwrap();
    for kind in [
        "chats",
        "mini",
        "notes",
        "record",
        "drafts",
        "permissions",
        "helpers",
    ] {
        store
            .write(
                &format!("{kind}/{id}"),
                &json!({"owned":kind,"sealed":"opaque"}),
            )
            .unwrap();
        store
            .write(&format!("{kind}/{keep}"), &json!({"keep":true}))
            .unwrap();
    }
    // A peer changed another record after the deleter loaded its library.
    let mut peer = Library::load(&store).unwrap();
    peer.chats[1].title = "Updated elsewhere".into();
    peer.extra.insert("future".into(), json!({"preserve":true}));
    peer.save(&store).unwrap();
    let deleted = delete_permanently(&store, &id, || Ok(())).unwrap().unwrap();
    assert_eq!(deleted.chat.id, id);
    assert!(deleted.cleanup_error.is_none());
    assert!(!pictures.exists());
    assert_eq!(
        std::fs::read_dir(temp.0.join("pictures")).unwrap().count(),
        0
    );
    let remaining = Library::load(&store).unwrap();
    assert_eq!(remaining.chats.len(), 1);
    assert_eq!(remaining.chats[0].title, "Updated elsewhere");
    assert_eq!(remaining.extra["future"], json!({"preserve":true}));
    for kind in [
        "chats",
        "mini",
        "notes",
        "record",
        "drafts",
        "permissions",
        "helpers",
    ] {
        assert!(store.read(&format!("{kind}/{id}")).unwrap().is_none());
        assert_eq!(
            store.read(&format!("{kind}/{keep}")).unwrap(),
            Some(json!({"keep":true}))
        );
    }
}

#[test]
fn failed_final_cleanup_restores_index_and_every_opaque_chat_store() {
    let temp = Temp::new();
    let store = Store::new(temp.0.join("store"));
    let mut library = Library::default();
    let id = library.create("retain on failure", false, "/owned");
    let pictures = temp.0.join("pictures").join(&id);
    std::fs::create_dir_all(pictures.join("nested")).unwrap();
    std::fs::write(
        pictures.join("nested/opaque.webp"),
        b"OGPS1 encrypted fixture",
    )
    .unwrap();
    library.save(&store).unwrap();
    let before = store.read("index").unwrap();
    for kind in [
        "chats",
        "mini",
        "notes",
        "record",
        "drafts",
        "permissions",
        "helpers",
    ] {
        store
            .write(&format!("{kind}/{id}"), &json!({"sealed":[kind, "opaque"]}))
            .unwrap();
    }
    let error = delete_permanently(&store, &id, || anyhow::bail!("Routine store refused write"))
        .unwrap_err();
    assert!(error.to_string().contains("Routine store refused"));
    assert_eq!(store.read("index").unwrap(), before);
    assert_eq!(
        std::fs::read(pictures.join("nested/opaque.webp")).unwrap(),
        b"OGPS1 encrypted fixture"
    );
    assert_eq!(
        std::fs::read_dir(temp.0.join("pictures")).unwrap().count(),
        1
    );
    for kind in [
        "chats",
        "mini",
        "notes",
        "record",
        "drafts",
        "permissions",
        "helpers",
    ] {
        assert_eq!(
            store.read(&format!("{kind}/{id}")).unwrap(),
            Some(json!({"sealed":[kind,"opaque"]}))
        );
    }
}

#[test]
fn routine_link_cleanup_shares_one_transaction_without_reentering_the_writer_lock() {
    use scoria::routines::RoutineService;
    let temp = Temp::new();
    let store = Store::new(temp.0.join("store"));
    let mut library = Library::default();
    let id = library.create("delete with routine", false, "/owned");
    let keep = library.create("keep with routine", false, "/owned");
    library.save(&store).unwrap();
    store
        .write(&format!("chats/{id}"), &json!({"messages":[]}))
        .unwrap();
    let service = RoutineService::new(store.clone()).unwrap();
    for chat in [&id, &keep] {
        service.add(json!({"chat":chat,"text":"Scheduled test task","rule":{"kind":"every","minutes":5}})).unwrap();
    }
    let worker = service.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(worker.delete_chat(&id).map(|chat| chat.is_some()));
    });
    assert!(
        rx.recv_timeout(std::time::Duration::from_secs(3))
            .expect("Deletion reentered the Store writer mutex")
            .unwrap()
    );
    assert_eq!(
        service
            .list()
            .unwrap()
            .iter()
            .map(|r| &r.chat)
            .collect::<Vec<_>>(),
        vec![&keep]
    );
    assert_eq!(Library::load(&store).unwrap().chats.len(), 1);
}

#[cfg(unix)]
#[test]
fn permanent_delete_refuses_picture_root_and_chat_directory_symlinks() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let store = Store::new(temp.0.join("store"));
    let mut library = Library::default();
    let id = library.create("guard symlink", false, "/owned");
    library.save(&store).unwrap();
    let before = store.read("index").unwrap();
    let outside = temp.0.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("preserve"), b"outside fixture").unwrap();
    let pictures = temp.0.join("pictures");
    symlink(&outside, &pictures).unwrap();
    assert!(delete_permanently(&store, &id, || Ok(())).is_err());
    assert_eq!(store.read("index").unwrap(), before);
    std::fs::remove_file(&pictures).unwrap();
    std::fs::create_dir(&pictures).unwrap();
    symlink(&outside, pictures.join(&id)).unwrap();
    assert!(delete_permanently(&store, &id, || Ok(())).is_err());
    assert_eq!(store.read("index").unwrap(), before);
    assert_eq!(
        std::fs::read(outside.join("preserve")).unwrap(),
        b"outside fixture"
    );
}
