use scoria::{model::Library, store::Store};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
#[test]
fn source_load_registers_orphan_projects_and_preserves_home_and_platform_paths() {
    let inputs = [
        json!({"chats":[],"folders":[]}),
        json!({"chats":[{"id":"orphan","folder":"/work/project"},{"id":"home","folder":"/work/private","space":""}],"folders":[]}),
        json!({"chats":[{"id":"case","folder":"/Work/A"}],"folders":[{"path":"/work/a","name":"Keep custom name","collapsed":true,"unknown":1}]}),
        json!({"chats":[{"id":"old","folder":"/a/OpenGhost/Chats/Question"}],"folders":[{"path":"/a/OpenGhost/Chats/Question","name":"Old registered path"}]}),
        json!({"chats":[{"id":"windows","folder":"C:\\old\\OpenGhost\\Chats\\Question"}],"folders":[]}),
        json!({"chats":[{"id":"trail","folder":"\\work\\group\\"},{"id":"same","folder":"\\work\\group\\"}],"folders":[]}),
        json!({"chats":[{"id":"new","folder":"/other"}],"folders":[{"path":"/unrelated","name":"Keep","folder":"/a/OpenGhost/Chats/Old","unknown":{"keep":true}}]}),
    ];
    let cases: Vec<_> = ["linux", "darwin", "win32"]
        .into_iter()
        .flat_map(|platform| {
            inputs
                .iter()
                .map(move |index| json!({"platform":platform,"index":index,"now":123456789}))
        })
        .collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-library-folders.cjs"))
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(json!(cases).to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        let mut library: Library = serde_json::from_value(case["index"].clone()).unwrap();
        library.restore_source_folders(123456789, case["platform"].as_str().unwrap());
        assert_eq!(
            json!({"folders":library.folders,"chats":library.chats.iter().map(|chat|json!({"id":chat.id,"folder":chat.folder})).collect::<Vec<_>>()}),
            expected,
            "{case}"
        );
    }
}
#[test]
fn legacy_load_is_read_only_and_authorized_save_keeps_generated_folder_against_baseline() {
    let root =
        std::env::temp_dir().join(format!("scoria-library-folders-{}", uuid::Uuid::new_v4()));
    let store = Store::new(root.join("store"));
    store.write("index",&json!({"version":1,"chats":[{"id":"legacy","folder":"/owned-fixture/legacy","title":"Legacy","opaque":"keep"}],"folders":[],"home":{"collapsed":true},"unknown":{"keep":1}})).unwrap();
    let before = std::fs::read(root.join("store/index.json")).unwrap();
    let mut library = Library::load(&store).unwrap();
    assert_eq!(library.folders.len(), 1);
    assert_eq!(library.folders[0]["name"], "legacy");
    assert_eq!(
        std::fs::read(root.join("store/index.json")).unwrap(),
        before
    );
    library.save(&store).unwrap();
    let saved = store.read("index").unwrap().unwrap();
    assert_eq!(saved["folders"].as_array().unwrap().len(), 1);
    assert_eq!(saved["chats"][0]["opaque"], "keep");
    assert_eq!(saved["unknown"], json!({"keep":1}));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn concurrent_inferred_folder_timestamps_do_not_conflict_with_independent_user_edits() {
    let root = std::env::temp_dir().join(format!("scoria-inferred-merge-{}", uuid::Uuid::new_v4()));
    let store = Store::new(root.join("store"));
    store.write("index",&json!({"version":1,"chats":[{"id":"legacy","folder":"/project","title":"Keep"}],"folders":[],"home":{}})).unwrap();
    let mut left = Library::load(&store).unwrap();
    let mut right = Library::load(&store).unwrap();
    left.folders.clear();
    right.folders.clear();
    left.restore_source_folders(100, "linux");
    right.restore_source_folders(200, "linux");
    left.chats[0].pinned = true;
    left.folders[0]["name"] = json!("Durable custom name");
    left.save(&store).unwrap();
    right.chats[0].archived = true;
    right.folders[0]["collapsed"] = json!(true);
    right.save(&store).unwrap();
    let saved = store.read("index").unwrap().unwrap();
    assert_eq!(saved["folders"][0]["added"], 100);
    assert_eq!(saved["folders"][0]["name"], "Durable custom name");
    assert_eq!(saved["folders"][0]["collapsed"], true);
    assert_eq!(saved["chats"][0]["pinned"], true);
    assert_eq!(saved["chats"][0]["archived"], true);
    assert!(saved.get("inferred_folders").is_none());
    let _ = std::fs::remove_dir_all(root);
}
