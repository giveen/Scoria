use scoria::{
    model::{Conversation, Library},
    store::Store,
};
use serde_json::json;
use std::{fs, path::PathBuf, thread};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-library-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store::new(self.0.join("store"))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stale_panes_preserve_new_chats_and_do_not_resurrect_deleted_chats() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let mut left = Library::load(&store).unwrap();
    let mut right = Library::load(&store).unwrap();
    let first = left.create("First", false, "/project");
    let second = right.create("Second", false, "/project");
    left.save(&store).unwrap();
    right.save(&store).unwrap();
    assert_eq!(Library::load(&store).unwrap().chats.len(), 2);
    left.save(&store).unwrap();
    assert!(left.chats.iter().any(|c| c.id == second));
    left.chats.retain(|c| c.id != second);
    left.save(&store).unwrap();
    right.save(&store).unwrap();
    assert_eq!(right.chats.len(), 1);
    assert_eq!(right.chats[0].id, first);
}
#[test]
fn independent_fields_merge_and_conflicting_edits_do_not_replace_newer_data() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let mut seed = Library::load(&store).unwrap();
    seed.create("Original", false, "/project");
    seed.save(&store).unwrap();
    let mut left = Library::load(&store).unwrap();
    let mut right = Library::load(&store).unwrap();
    left.chats[0].pinned = true;
    left.save(&store).unwrap();
    right.chats[0].archived = true;
    right.save(&store).unwrap();
    assert!(right.chats[0].pinned && right.chats[0].archived);
    let mut left = Library::load(&store).unwrap();
    let mut right = Library::load(&store).unwrap();
    left.chats[0].title = "Left".into();
    right.chats[0].title = "Right".into();
    left.save(&store).unwrap();
    assert!(right.save(&store).is_err());
    assert_eq!(Library::load(&store).unwrap().chats[0].title, "Left");
}
#[test]
fn temporary_chats_remain_in_memory_and_never_reach_the_index_or_conversation_store() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let mut library = Library::load(&store).unwrap();
    let id = library.create("Temporary secret", true, "/project");
    library.save(&store).unwrap();
    assert_eq!(library.chats.len(), 1);
    assert!(
        store.read("index").unwrap().unwrap()["chats"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    library
        .save_conversation(&store, &id, &Conversation::default())
        .unwrap();
    assert!(store.read(&format!("chats/{id}")).unwrap().is_none());
}
#[test]
fn shared_store_updates_are_atomic_and_noop_refreshes_do_not_publish_changes() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let handles: Vec<_> = (0..16)
        .map(|id| {
            let store = store.clone();
            thread::spawn(move || {
                store
                    .update("counter", |value| {
                        let mut value = value.unwrap_or(json!({"ids":[]}));
                        value["ids"].as_array_mut().unwrap().push(id.into());
                        Ok(value)
                    })
                    .unwrap()
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
    assert_eq!(
        store.read("counter").unwrap().unwrap()["ids"]
            .as_array()
            .unwrap()
            .len(),
        16
    );
    let revision = store.revision();
    store.update("counter", |v| Ok(v.unwrap())).unwrap();
    assert_eq!(store.revision(), revision);
}
