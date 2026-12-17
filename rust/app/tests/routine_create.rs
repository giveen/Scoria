use scoria::{
    routines::{Clock, RoutineService},
    store::Store,
};
use serde_json::json;
use std::{fs, path::PathBuf, sync::Arc};
struct FixedClock;
impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        1_800_000_000_000
    }
}
struct Fixture {
    root: PathBuf,
    store: Store,
    service: RoutineService,
}
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-routine-create-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.join("store"));
        let service =
            RoutineService::with_clock(store.clone(), Arc::new(FixedClock), "UTC").unwrap();
        store.write("index",&json!({"version":1,"chats":[{"id":"original","title":"Keep original","folder":"/owned-original","space":"original"}],"folders":[],"home":{"collapsed":true},"unknown":{"retain":true}})).unwrap();
        Self {
            root,
            store,
            service,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[test]
fn dedicated_routine_creation_keeps_kind_model_effort_and_initial_source_event() {
    for kind in ["chat", ""] {
        let f = Fixture::new();
        let item=f.service.create_owned(json!({"text":"Check the owned fixture","rule":{"kind":"every","minutes":60},"kind":kind,"model":"saved-model","nativeProvider":"custom","effort":"high","locale":"en"})).unwrap();
        assert!(item.own);
        let index = f.store.read("index").unwrap().unwrap();
        let chat = index["chats"].as_array().unwrap().last().unwrap();
        assert_eq!(chat["id"], item.chat);
        assert_eq!(chat["routine"], true);
        assert!(chat["space"].is_string());
        assert_eq!(
            chat.get("kind").and_then(|kind| kind.as_str()),
            if kind == "chat" { Some("chat") } else { None }
        );
        assert_eq!(chat["model"], "saved-model");
        assert_eq!(chat["effort"], "high");
        assert_eq!(index["unknown"], json!({"retain":true}));
        assert_eq!(index["chats"][0]["id"], "original");
        let body = f
            .store
            .read(&format!("chats/{}", item.chat))
            .unwrap()
            .unwrap();
        assert_eq!(body["messages"][0]["role"], "routine");
        assert_eq!(body["messages"][0]["kind"], "set");
        assert_eq!(body["messages"][0]["routine"], item.id);
        assert!(body["messages"][0]["say"].is_string());
        assert_eq!(body["tokens"], 0);
        assert_eq!(f.service.list().unwrap().len(), 1);
    }
}
#[test]
fn invalid_task_or_deadline_never_publishes_a_chat_or_schedule() {
    let f = Fixture::new();
    let before = f.store.read("index").unwrap();
    for data in [
        json!({"text":"","rule":{"kind":"every","minutes":60}}),
        json!({"text":"Past","rule":{"kind":"once","at":1}}),
        json!({"text":"Invalid","rule":{"kind":"weekly","time":"bad"}}),
    ] {
        assert!(f.service.create_owned(data).is_err());
        assert_eq!(f.store.read("index").unwrap(), before);
        assert!(f.service.list().unwrap().is_empty());
        assert!(!f.root.join("store/chats").exists());
    }
}
