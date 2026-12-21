use scoria::desk::{Brief, ClaimPath, Desk, Kind};
use scoria::permissions::Platform;
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

struct Workspace(PathBuf);
impl Workspace {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-desk-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
    fn text(&self) -> String {
        self.0.to_string_lossy().into_owned()
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn brief(chat: &str, helper: Option<&str>, cwd: &str) -> Brief {
    Brief {
        chat: chat.into(),
        helper: helper.map(str::to_owned),
        title: "Owned task".into(),
        task: "Owned work".into(),
        cwd: cwd.into(),
    }
}

fn path(root: &Workspace, given: &str) -> ClaimPath {
    ClaimPath::resolve(root.path(), &root.path().join(".private"), given).unwrap()
}

fn peers(actors: &[scoria::desk::Actor]) -> Vec<Vec<String>> {
    actors
        .iter()
        .map(|actor| {
            actor
                .peers()
                .unwrap()
                .into_iter()
                .map(|peer| peer.brief.chat)
                .collect()
        })
        .collect()
}

#[test]
fn peers_require_overlapping_folders_and_finished_notes_clear_on_enter() {
    let root = Workspace::new();
    let dir = root.text();
    let sibling = Workspace::new();
    let desk = Desk::new(Platform::Linux);
    let a = desk.enter(brief("a", None, &dir)).unwrap();
    let b = desk
        .enter(brief(
            "b",
            Some("h1"),
            &root.path().join("sub").to_string_lossy(),
        ))
        .unwrap();
    let outside = desk.enter(brief("c", None, &sibling.text())).unwrap();
    assert_eq!(peers(&[a.clone(), b.clone()]), vec![vec!["b"], vec!["a"]]);

    std::fs::write(root.path().join("other.rs"), "x").unwrap();
    let other = path(&root, "other.rs");
    assert!(b.claim(&other, "other.rs".into()).unwrap().is_none());
    b.leave();
    // A left helper with files is remembered as a finished note for overlapping agents only.
    assert!(a.finished().unwrap().iter().any(|p| p.brief.chat == "b"));
    assert!(
        !outside
            .finished()
            .unwrap()
            .iter()
            .any(|p| p.brief.chat == "b")
    );
    // Re-entering the same chat/helper clears its finished note.
    let b2 = desk.enter(brief("b", Some("h1"), &root.text())).unwrap();
    assert!(!a.finished().unwrap().iter().any(|p| p.brief.chat == "b"));
    drop(b2);
    // A leave without files records no finished note.
    let c = desk.enter(brief("c", None, &dir)).unwrap();
    assert_eq!(peers(&[a.clone(), c]), vec![vec!["c"], vec!["a"]]);
    desk.close();
    assert!(!a.active());
}

#[test]
fn claims_are_resolved_scoped_and_holder_claim_is_atomic() {
    let root = Workspace::new();
    let dir = root.text();
    std::fs::write(root.path().join("main.rs"), "x").unwrap();
    let desk = Desk::new(Platform::Linux);
    let a = desk.enter(brief("a", None, &dir)).unwrap();
    let b = desk.enter(brief("b", None, &dir)).unwrap();
    let target = path(&root, "main.rs");
    assert!(ClaimPath::resolve(root.path(), &root.path().join(".private"), "../outside").is_err());
    assert!(a.holder(&target).unwrap().is_none());
    assert!(a.claim(&target, "main.rs".into()).unwrap().is_none());
    let held = b.claim(&target, "src/main.rs".into()).unwrap().unwrap();
    assert_eq!(held.brief.chat, "a");
    // The losing claim never adds its shown path; the holder's peer list stays empty.
    assert_eq!(b.peers().unwrap()[0].files, vec!["main.rs".to_string()]);
    assert_eq!(a.peers().unwrap()[0].files, Vec::<String>::new());
    b.leave();
    let again = desk.enter(brief("b", None, &dir)).unwrap();
    assert_eq!(
        again
            .claim(&target, "src/main.rs".into())
            .unwrap()
            .unwrap()
            .brief
            .chat,
        "a"
    );
    desk.revoke_chat("a");
    assert!(!a.active());
    assert!(again.peers().unwrap().is_empty());
}

#[test]
fn named_matches_shown_path_or_distinct_file_name() {
    let root = Workspace::new();
    let dir = root.text();
    let desk = Desk::new(Platform::Linux);
    let a = desk.enter(brief("a", None, &dir)).unwrap();
    let b = desk.enter(brief("b", None, &dir)).unwrap();
    let target = path(&root, "src/owned.rs");
    assert!(b.claim(&target, "src/owned.rs".into()).unwrap().is_none());
    let named = a.named("edit src/owned.rs now").unwrap().unwrap();
    assert_eq!(
        (named.peer.brief.chat.as_str(), named.shown.as_str()),
        ("b", "src/owned.rs")
    );
    assert!(a.named("edit owned.rs now").unwrap().is_some());
    // Short names and names without a dot are matched only by the full shown path.
    let short = path(&root, "src/a.c");
    desk.enter(brief("c", None, &dir)).unwrap();
    let c = desk.enter(brief("d", None, &dir)).unwrap();
    assert!(a.claim(&short, "src/a.c".into()).unwrap().is_none());
    assert!(c.named("touch a.c").unwrap().is_none());
    assert_eq!(c.named("see src/a.c").unwrap().unwrap().shown, "src/a.c");
    let no_dot = path(&root, "src/Makefile");
    assert!(a.claim(&no_dot, "src/Makefile".into()).unwrap().is_none());
    assert!(c.named("make Makefile").unwrap().is_none());
    assert_eq!(
        c.named("see src/Makefile").unwrap().unwrap().shown,
        "src/Makefile"
    );
    assert!(a.named("nothing here").unwrap().is_none());
    assert!(a.named(&"x".repeat(4 * 1024 * 1024 + 1)).is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn one_job_of_a_kind_runs_per_shared_folder_and_wait_reports_peer() {
    let root = Workspace::new();
    let dir = root.text();
    let desk = Desk::new(Platform::Linux);
    let a = desk.enter(brief("a", None, &dir)).unwrap();
    let b = desk.enter(brief("b", None, &dir)).unwrap();
    let cancel = AtomicBool::new(false);
    let deadline = Instant::now() + Duration::from_secs(30);
    let lease = a
        .take(Kind::Build, &cancel, deadline, |_| {})
        .await
        .unwrap();
    let waited = Arc::new(AtomicUsize::new(0));
    let seen = waited.clone();
    let child = desk.enter(brief("c", None, &dir)).unwrap();
    let task = tokio::spawn(async move {
        let cancel = AtomicBool::new(false);
        let lease = child
            .take(
                Kind::Build,
                &cancel,
                Instant::now() + Duration::from_secs(30),
                |peer| {
                    assert_eq!(peer.brief.chat, "a");
                    seen.fetch_add(1, Ordering::AcqRel);
                },
            )
            .await
            .unwrap();
        drop(lease);
    });
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(waited.load(Ordering::Acquire) >= 1);
    drop(lease);
    task.await.unwrap();
    // Different kinds do not wait.
    let _other = a
        .take(Kind::Git, &AtomicBool::new(false), deadline, |_| {})
        .await
        .unwrap();
    assert_eq!(b.peers().unwrap().len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_deadline_and_revoked_waits_fail_without_granting_a_lease() {
    let root = Workspace::new();
    let dir = root.text();
    let desk = Desk::new(Platform::Linux);
    let a = desk.enter(brief("a", None, &dir)).unwrap();
    let b = desk.enter(brief("b", None, &dir)).unwrap();
    let held = a
        .take(
            Kind::Git,
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(30),
            |_| {},
        )
        .await
        .unwrap();
    let refused = b
        .take(
            Kind::Git,
            &AtomicBool::new(false),
            Instant::now() + Duration::from_millis(30),
            |_| {},
        )
        .await;
    assert!(refused.is_err());
    let cancel = AtomicBool::new(true);
    assert!(
        b.take(
            Kind::Git,
            &cancel,
            Instant::now() + Duration::from_secs(30),
            |_| {},
        )
        .await
        .is_err()
    );
    drop(held);
    // A revoked actor cannot acquire a lease even when no other job runs.
    a.leave();
    let revoked = a
        .take(
            Kind::Git,
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(30),
            |_| {},
        )
        .await;
    assert!(revoked.is_err());
}

#[tokio::test(flavor = "current_thread")]
async fn closing_releases_waiters_and_old_leases_do_not_clear_new_jobs() {
    let root = Workspace::new();
    let dir = root.text();
    let desk = Desk::new(Platform::Linux);
    let a = desk.enter(brief("a", None, &dir)).unwrap();
    let b = desk.enter(brief("b", None, &dir)).unwrap();
    let first = a
        .take(
            Kind::Git,
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(30),
            |_| {},
        )
        .await
        .unwrap();
    let waiter = {
        let desk = desk.clone();
        let dir = dir.clone();
        tokio::spawn(async move {
            let actor = desk.enter(brief("c", None, &dir)).unwrap();
            actor
                .take(
                    Kind::Git,
                    &AtomicBool::new(false),
                    Instant::now() + Duration::from_secs(30),
                    |_| {},
                )
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(30)).await;
    drop(first);
    waiter.await.unwrap().unwrap();
    // A released lease is one-shot: dropping it again cannot clear another job.
    let lease = b
        .take(
            Kind::Build,
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(30),
            |_| {},
        )
        .await
        .unwrap();
    drop(lease);
    let next = b
        .take(
            Kind::Build,
            &AtomicBool::new(false),
            Instant::now() + Duration::from_secs(30),
            |_| {},
        )
        .await;
    assert!(next.is_ok());
    desk.close();
}

#[test]
fn brief_budgets_and_closed_desk_are_rejected() {
    let desk = Desk::new(Platform::Linux);
    assert!(desk.enter(brief("", None, "/tmp")).is_err());
    assert!(desk.enter(brief("a", Some(""), "/tmp")).is_err());
    let mut huge = brief("a", None, "/tmp");
    huge.title = "t".repeat(16 * 1024 + 1);
    assert!(desk.enter(huge).is_err());
    let mut huge = brief("a", None, "/tmp");
    huge.task = "t".repeat(64 * 1024 + 1);
    assert!(desk.enter(huge).is_err());
    let mut huge = brief("a", None, "/tmp");
    huge.cwd = "t".repeat(32 * 1024 + 1);
    assert!(desk.enter(huge).is_err());
    let actor = desk.enter(brief("a", None, "/tmp")).unwrap();
    assert!(actor.update("new".into(), "task".into()).is_ok());
    assert!(
        actor
            .update("t".repeat(16 * 1024 + 1), String::new())
            .is_err()
    );
    desk.close();
    assert!(desk.enter(brief("b", None, "/tmp")).is_err());
    assert!(actor.update("x".into(), "y".into()).is_err());
    assert!(!actor.active());
}

#[test]
fn claim_paths_resolve_within_the_workspace() {
    let root = Workspace::new();
    let private = root.path().join(".private");
    std::fs::create_dir(&private).unwrap();
    std::fs::write(root.path().join("ok.txt"), "x").unwrap();
    assert_eq!(path(&root, "ok.txt"), path(&root, "./ok.txt"));
    assert!(ClaimPath::resolve(root.path(), &private, "").is_err());
    assert!(ClaimPath::resolve(root.path(), &private, "../outside.txt").is_err());
    assert!(ClaimPath::resolve(&private, &private, "secret").is_err());
}
