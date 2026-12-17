use super::*;
#[test]
fn final_creation_failure_rolls_back_chat_index_and_routine_state() {
    let root =
        std::env::temp_dir().join(format!("scoria-routine-rollback-{}", uuid::Uuid::new_v4()));
    let store = Store::new(root.join("store"));
    let service = RoutineService::new(store.clone()).unwrap();
    let before_index =
        json!({"version":1,"chats":[],"folders":[],"home":{"collapsed":true},"unknown":"keep"});
    store.write("index", &before_index).unwrap();
    let before_routines = store.read(KEY).unwrap();
    let error=service.create_owned_using(json!({"text":"Owned rollback fixture","rule":{"kind":"every","minutes":60},"model":"fixture"}),||Err(anyhow::anyhow!("Fixture failure after publishing"))).unwrap_err();
    assert!(error.to_string().contains("after publishing"));
    assert_eq!(store.read("index").unwrap(), Some(before_index));
    assert_eq!(store.read(KEY).unwrap(), before_routines);
    assert!(
        std::fs::read_dir(root.join("store/chats"))
            .unwrap()
            .next()
            .is_none()
    );
    let _ = std::fs::remove_dir_all(root);
}
