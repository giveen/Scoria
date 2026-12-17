use scoria::{
    model,
    routines::{Clock, RoutineService},
    store::Store,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Arc};
const KINDS: [&str; 7] = [
    "chats",
    "mini",
    "notes",
    "record",
    "drafts",
    "permissions",
    "helpers",
];
struct FixedClock;
impl Clock for FixedClock {
    fn now_ms(&self) -> i64 {
        1_800_000_000_000
    }
}
struct Fixture {
    root: PathBuf,
    store: Store,
    path: String,
}
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-project-delete-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("actual-project")).unwrap();
        fs::write(
            root.join("actual-project/keep.txt"),
            "Never delete actual project files",
        )
        .unwrap();
        let store = Store::new(root.join("profile/store"));
        let path = root.join("actual-project").to_string_lossy().into_owned();
        store.write("index",&json!({"version":1,"folders":[{"path":path,"name":"Owned project","collapsed":false},{"path":"/other","name":"Other"}],"chats":[{"id":"first","folder":path,"title":"First","opaque":{"retain":true}},{"id":"second","folder":path,"title":"","kind":"chat","archived":true,"lock":{"sealed":"opaque"}},{"id":"third","folder":path,"title":"Third","routine":true,"trashed":true},{"id":"home","folder":path,"space":"home-space","title":"Home"},{"id":"other","folder":"/other","title":"Other"}],"home":{"collapsed":true},"unrelated":"preserve"})).unwrap();
        for id in ["first", "second", "third", "home", "other"] {
            for kind in KINDS {
                store
                    .write(
                        &format!("{kind}/{id}"),
                        &json!({"opaque":format!("{kind}:{id}")}),
                    )
                    .unwrap();
            }
            let pictures = root.join(format!("profile/pictures/{id}"));
            fs::create_dir_all(&pictures).unwrap();
            fs::write(pictures.join("saved.webp"), format!("OGPS1-opaque-{id}")).unwrap();
        }
        Self { root, store, path }
    }
    fn index(&self) -> Value {
        self.store.read("index").unwrap().unwrap()
    }
    fn service(&self) -> RoutineService {
        RoutineService::with_clock(self.store.clone(), Arc::new(FixedClock), "UTC").unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn project_deletion_removes_all_source_stores_and_owned_pictures_but_never_project_files() {
    let f = Fixture::new();
    let deleted = model::delete_project_permanently(&f.store, &f.path, false, || Ok(())).unwrap();
    assert_eq!(
        deleted
            .iter()
            .map(|item| item.chat.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "second", "third"]
    );
    assert!(deleted.iter().all(|item| item.cleanup_error.is_none()));
    for id in ["first", "second", "third"] {
        for kind in KINDS {
            assert!(f.store.read(&format!("{kind}/{id}")).unwrap().is_none());
        }
        assert!(!f.root.join(format!("profile/pictures/{id}")).exists());
    }
    for id in ["home", "other"] {
        for kind in KINDS {
            assert!(f.store.read(&format!("{kind}/{id}")).unwrap().is_some());
        }
        assert!(
            f.root
                .join(format!("profile/pictures/{id}/saved.webp"))
                .exists()
        );
    }
    assert_eq!(f.index()["chats"].as_array().unwrap().len(), 2);
    assert_eq!(f.index()["folders"].as_array().unwrap().len(), 1);
    assert_eq!(f.index()["unrelated"], "preserve");
    assert_eq!(f.index()["home"], json!({"collapsed":true}));
    assert_eq!(
        fs::read_to_string(f.root.join("actual-project/keep.txt")).unwrap(),
        "Never delete actual project files"
    );
}
#[test]
fn later_failure_restores_every_body_index_and_opaque_picture_in_the_project() {
    let f = Fixture::new();
    let before = f.index();
    let error = model::delete_project_permanently(&f.store, &f.path, false, || {
        Err(anyhow::anyhow!("Owned fixture final-write failure"))
    })
    .unwrap_err();
    assert!(error.to_string().contains("fixture final-write failure"));
    assert_eq!(f.index(), before);
    for id in ["first", "second", "third"] {
        for kind in KINDS {
            assert_eq!(
                f.store.read(&format!("{kind}/{id}")).unwrap().unwrap(),
                json!({"opaque":format!("{kind}:{id}")})
            );
        }
        assert_eq!(
            fs::read(f.root.join(format!("profile/pictures/{id}/saved.webp"))).unwrap(),
            format!("OGPS1-opaque-{id}").as_bytes()
        );
    }
}
#[cfg(unix)]
#[test]
fn unsafe_picture_directory_aborts_before_deletion_and_restores_earlier_staged_pictures() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let before = f.index();
    fs::remove_dir_all(f.root.join("profile/pictures/second")).unwrap();
    symlink(
        f.root.join("actual-project"),
        f.root.join("profile/pictures/second"),
    )
    .unwrap();
    assert!(model::delete_project_permanently(&f.store, &f.path, false, || Ok(())).is_err());
    assert_eq!(f.index(), before);
    assert!(f.root.join("profile/pictures/first/saved.webp").exists());
    assert!(f.root.join("actual-project/keep.txt").exists());
}
#[test]
fn scheduler_owned_project_deletion_removes_routine_links_atomically() {
    let f = Fixture::new();
    let service = f.service();
    for id in ["first", "third", "other"] {
        service
            .add(json!({"chat":id,"text":"Fixture task","rule":{"kind":"every","minutes":60}}))
            .unwrap();
    }
    let deleted = service.delete_project(&f.path, false).unwrap();
    assert_eq!(deleted.len(), 3);
    let remaining = service.list().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].chat, "other");
}
#[test]
fn active_scheduler_run_prevents_project_deletion_without_mutation() {
    let f = Fixture::new();
    let service = f.service();
    let routine = service
        .add(json!({"chat":"first","text":"Fixture task","rule":{"kind":"every","minutes":60}}))
        .unwrap();
    let _ticket = service.run_now(&routine.id).unwrap();
    let before = f.index();
    assert!(
        service
            .delete_project(&f.path, false)
            .unwrap_err()
            .to_string()
            .contains("still owns")
    );
    assert_eq!(f.index(), before);
    assert_eq!(service.list().unwrap().len(), 1);
    assert!(f.store.read("chats/first").unwrap().is_some());
}
#[test]
fn stale_or_empty_project_path_is_rejected_before_any_store_change() {
    let f = Fixture::new();
    let before = f.index();
    assert!(model::delete_project_permanently(&f.store, "", false, || Ok(())).is_err());
    assert!(model::delete_project_permanently(&f.store, "/missing", false, || Ok(())).is_err());
    assert_eq!(f.index(), before);
}
