use scoria::{
    commands::Commands,
    permissions::Mode,
    rules::{
        EffectFuture, EventContext, HookContext, Notifier, Prompt, PromptRequest, RulesRuntime,
    },
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};
struct Fixture {
    root: PathBuf,
    runtime: RulesRuntime,
}
impl Fixture {
    fn new(notify: Option<Notifier>) -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-rules-runtime-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("project")).unwrap();
        let runtime = RulesRuntime::with_environment(
            root.clone(),
            root.join("private"),
            BTreeMap::from([
                ("PATH".into(), "/bin:/usr/bin".into()),
                ("HOME".into(), root.to_string_lossy().into_owned()),
                ("CLAUDE_EFFORT".into(), "ambient".into()),
            ]),
            Commands::default(),
            notify,
        )
        .unwrap();
        Self { root, runtime }
    }
    fn cwd(&self) -> String {
        self.root.join("project").to_string_lossy().into_owned()
    }
    fn context<'a>(&self, cwd: &'a str, cancel: Arc<AtomicBool>) -> EventContext<'a> {
        EventContext {
            hook: HookContext {
                chat: "owned-chat",
                cwd,
                mode: Mode::Ask,
                effort: None,
                agent: None,
            },
            lang: "en",
            cancel,
            eligible: true,
            prompt: None,
        }
    }
    fn rules(&self, actions: Vec<Value>) {
        self.runtime
            .service()
            .write_user(&[
                json!({"id":"owned-rule","name":"Owned rule","event":"PreToolUse","then":actions}),
            ])
            .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.runtime.begin_shutdown();
        let _ = fs::remove_dir_all(&self.root);
    }
}
#[cfg(unix)]
async fn wait_file(path: &std::path::Path) {
    let until = Instant::now() + Duration::from_secs(4);
    while !path.exists() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        path.exists(),
        "owned fixture did not produce {}",
        path.display()
    );
}
#[cfg(unix)]
fn node() -> String {
    let out = std::process::Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().into()
}
#[cfg(unix)]
fn script() -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/support/rules-runtime.cjs")
        .to_string_lossy()
        .into_owned()
}
#[cfg(unix)]
fn child(mode: &str, marker: &std::path::Path, async_: bool) -> Value {
    json!({"type":"command","command":node(),"args":[script(),mode,marker],"async":async_,"timeout":5})
}
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|text| {
        text.split_once(") ")
            .is_some_and(|(_, tail)| !tail.starts_with(['Z', 'X', 'x']))
    })
}
#[cfg(target_os = "linux")]
async fn gone(pid: u32) {
    let until = Instant::now() + Duration::from_secs(2);
    while alive(pid) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!alive(pid), "owned process {pid} survived");
}

#[cfg(unix)]
#[tokio::test]
async fn typed_service_grants_reject_forged_project_scope_and_keep_reviewed_snapshots() {
    let fixture = Fixture::new(None);
    let cwd = fixture.cwd();
    let folder = PathBuf::from(&cwd);
    let old = fixture.root.join("old");
    let new = fixture.root.join("new");
    fs::create_dir_all(folder.join(".openghost")).unwrap();
    let file = folder.join(".openghost/rules.json");
    let rule = |marker: &std::path::Path| json!({"id":"project","name":"Project rule","event":"PreToolUse","scope":"user","approved":true,"then":[child("inspect",marker,false)]});
    fs::write(&file, json!({"rules":[rule(&old)]}).to_string()).unwrap();
    let ctx = || fixture.context(&cwd, Arc::new(AtomicBool::new(false)));
    assert!(
        fixture
            .runtime
            .fire("PreToolUse", &json!({}), ctx())
            .await
            .unwrap()
            .is_none()
    );
    assert!(!old.exists());
    let review = fixture.runtime.service().project(&folder, true).unwrap();
    fixture
        .runtime
        .service()
        .trust_project(&folder, review.digest.as_deref().unwrap())
        .unwrap();
    fixture
        .runtime
        .fire("PreToolUse", &json!({}), ctx())
        .await
        .unwrap();
    assert!(old.exists());
    fs::remove_file(&old).unwrap();
    fs::write(&file, json!({"rules":[rule(&new)]}).to_string()).unwrap();
    fixture
        .runtime
        .fire("PreToolUse", &json!({}), ctx())
        .await
        .unwrap();
    assert!(old.exists());
    assert!(!new.exists());
    fixture.runtime.service().invalidate(&folder).unwrap();
    assert!(
        fixture
            .runtime
            .fire("PreToolUse", &json!({}), ctx())
            .await
            .unwrap()
            .is_none()
    );
    assert!(!new.exists());
    fixture.runtime.shutdown().await;
}
#[tokio::test]
async fn eligibility_private_and_closed_admission_precede_notify_and_journal_effects() {
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = notices.clone();
    let fixture = Fixture::new(Some(Arc::new(move |notice| {
        seen.lock().unwrap().push(notice.key);
        Ok(())
    })));
    fixture.rules(vec![
        json!({"type":"notify","text":"must not show"}),
        json!({"type":"log"}),
    ]);
    let cwd = fixture.cwd();
    let mut context = fixture.context(&cwd, Arc::new(AtomicBool::new(false)));
    context.eligible = false;
    assert!(
        fixture
            .runtime
            .fire("PreToolUse", &json!({}), context)
            .await
            .unwrap()
            .is_none()
    );
    fs::create_dir_all(fixture.root.join("private/project")).unwrap();
    let private = fixture
        .root
        .join("private/project")
        .to_string_lossy()
        .into_owned();
    assert!(
        fixture
            .runtime
            .fire(
                "PreToolUse",
                &json!({}),
                fixture.context(&private, Arc::new(AtomicBool::new(false)))
            )
            .await
            .is_err()
    );
    fixture.runtime.begin_shutdown();
    assert!(
        fixture
            .runtime
            .fire(
                "PreToolUse",
                &json!({}),
                fixture.context(&cwd, Arc::new(AtomicBool::new(false)))
            )
            .await
            .is_err()
    );
    assert!(notices.lock().unwrap().is_empty());
    assert!(fixture.runtime.service().store().journal(0.).is_empty());
    fixture.runtime.shutdown().await;
}
#[cfg(unix)]
#[tokio::test]
async fn async_handlers_survive_turn_completion_and_effort_is_only_sync_noncheck() {
    let fixture = Fixture::new(None);
    let cwd = fixture.cwd();
    let sync = fixture.root.join("sync");
    let async_ = fixture.root.join("async");
    let check = fixture.root.join("check");
    let quote = |value: &str| format!("'{}'", value.replace('\'', "'\\''"));
    let check_command = format!(
        "{} {} inspect {}",
        quote(&node()),
        quote(&script()),
        quote(&check.to_string_lossy())
    );
    fixture.rules(vec![
        child("inspect", &sync, false),
        child("inspect", &async_, true),
        json!({"type":"check","command":check_command,"timeout":5}),
    ]);
    let turn = Arc::new(AtomicBool::new(false));
    let effort = json!("high");
    let mut context = fixture.context(&cwd, turn.clone());
    context.hook.effort = Some(&effort);
    let fake_cwd = fixture
        .root
        .join("private/forged")
        .to_string_lossy()
        .into_owned();
    fixture
        .runtime
        .fire("PreToolUse", &json!({"extra":{"cwd":fake_cwd}}), context)
        .await
        .unwrap();
    turn.store(true, Ordering::Release);
    wait_file(&async_).await;
    for (marker, expected) in [(&sync, "high"), (&async_, "ambient"), (&check, "ambient")] {
        let data: Value = serde_json::from_slice(&fs::read(marker).unwrap()).unwrap();
        assert_eq!(data["env"]["CLAUDE_EFFORT"], expected);
        assert_eq!(data["input"]["effort"]["level"], "high");
        assert_eq!(data["cwd"], cwd);
        assert_eq!(data["env"]["CLAUDE_PROJECT_DIR"], cwd);
        assert_eq!(data["input"]["cwd"], fake_cwd);
    }
    let marker = fixture.root.join("delayed-pid");
    let done = fixture.root.join("done");
    let mut delayed = child("delayed", &marker, true);
    delayed["args"].as_array_mut().unwrap().push(json!(done));
    fixture.rules(vec![delayed]);
    let turn = Arc::new(AtomicBool::new(false));
    fixture
        .runtime
        .fire(
            "PreToolUse",
            &json!({}),
            fixture.context(&cwd, turn.clone()),
        )
        .await
        .unwrap();
    turn.store(true, Ordering::Release);
    wait_file(&done).await;
    fixture.runtime.shutdown().await;
    assert_eq!(fixture.runtime.task_count(), 0);
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn owned_async_children_have_distinct_jobs_and_shutdown_reaps_every_one() {
    let fixture = Fixture::new(None);
    let cwd = fixture.cwd();
    let markers = (0..4)
        .map(|n| fixture.root.join(format!("child-{n}")))
        .collect::<Vec<_>>();
    fixture.rules(
        markers
            .iter()
            .map(|marker| child("wait", marker, true))
            .collect(),
    );
    fixture
        .runtime
        .fire(
            "PreToolUse",
            &json!({}),
            fixture.context(&cwd, Arc::new(AtomicBool::new(false))),
        )
        .await
        .unwrap();
    let mut pids = std::collections::BTreeSet::new();
    for marker in &markers {
        wait_file(marker).await;
        pids.insert(fs::read_to_string(marker).unwrap().parse::<u32>().unwrap());
    }
    assert_eq!(pids.len(), 4);
    assert_eq!(fixture.runtime.task_count(), 4);
    fixture.runtime.begin_shutdown();
    fixture.runtime.shutdown().await;
    for pid in pids {
        gone(pid).await;
    }
    assert_eq!(fixture.runtime.task_count(), 0);
}

struct Pending {
    cancel: Arc<AtomicBool>,
    dropped: Arc<AtomicBool>,
}
impl Future for Pending {
    type Output = anyhow::Result<Value>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Pending
    }
}
impl Drop for Pending {
    fn drop(&mut self) {
        assert!(self.cancel.load(Ordering::Acquire));
        self.dropped.store(true, Ordering::Release);
    }
}
#[tokio::test]
async fn prompt_callbacks_are_owned_and_cancellation_or_shutdown_cannot_return_allow() {
    for shutdown in [false, true] {
        let fixture = Fixture::new(None);
        fixture.rules(vec![
            json!({"type":"prompt","prompt":"Check $ARGUMENTS","timeout":5}),
        ]);
        let cwd = fixture.cwd();
        let dropped = Arc::new(AtomicBool::new(false));
        let seen = dropped.clone();
        let started = Arc::new(AtomicBool::new(false));
        let entered = started.clone();
        let prompt: Prompt = Arc::new(move |request: PromptRequest| -> EffectFuture {
            assert_eq!(request.chat, "owned-chat");
            assert_eq!(request.messages.len(), 2);
            assert!(request.deadline > Instant::now());
            entered.store(true, Ordering::Release);
            Box::pin(Pending {
                cancel: request.cancel,
                dropped: seen.clone(),
            })
        });
        let turn = Arc::new(AtomicBool::new(false));
        let mut context = fixture.context(&cwd, turn.clone());
        context.prompt = Some(prompt);
        let facts = json!({});
        let mut fire = Box::pin(fixture.runtime.fire("PreToolUse", &facts, context));
        let until = Instant::now() + Duration::from_secs(2);
        while !started.load(Ordering::Acquire) && Instant::now() < until {
            tokio::select! {_=&mut fire=>panic!("prompt unexpectedly returned"),_=tokio::time::sleep(Duration::from_millis(5))=>{}}
        }
        assert!(started.load(Ordering::Acquire));
        if shutdown {
            fixture.runtime.begin_shutdown();
        } else {
            turn.store(true, Ordering::Release);
        }
        assert!(fire.await.is_err());
        fixture.runtime.shutdown().await;
        assert!(dropped.load(Ordering::Acquire));
        assert_eq!(fixture.runtime.task_count(), 0);
    }
}
#[tokio::test]
async fn journal_failure_is_diagnostic_and_never_replaces_a_deny() {
    let fixture = Fixture::new(None);
    fixture.rules(vec![
        json!({"type":"deny","reason":"Keep denied"}),
        json!({"type":"log"}),
    ]);
    fs::create_dir_all(fixture.root.join("Scoria/rules.log")).unwrap();
    let cwd = fixture.cwd();
    let result = fixture
        .runtime
        .fire(
            "PreToolUse",
            &json!({}),
            fixture.context(&cwd, Arc::new(AtomicBool::new(false))),
        )
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.outcome.decision.as_deref(), Some("deny"));
    assert_eq!(result.outcome.reason, "Keep denied");
    assert!(!fixture.runtime.diagnostics().is_empty());
    fixture.runtime.shutdown().await;
}
#[test]
fn blocking_worker_wrappers_preserve_notice_identity_and_journal() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    let fixture = Fixture::new(Some(Arc::new(move |notice| {
        sink.lock()
            .unwrap()
            .push(json!({"key":notice.key,"title":notice.title,"text":notice.text}));
        Ok(())
    })));
    fixture.rules(vec![
        json!({"type":"notify","text":"Hi {command}"}),
        json!({"type":"log"}),
    ]);
    let cwd = fixture.cwd();
    fixture
        .runtime
        .fire_blocking(
            "PreToolUse",
            &json!({"command":"git status"}),
            fixture.context(&cwd, Arc::new(AtomicBool::new(false))),
        )
        .unwrap()
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![
            json!({"key":"rule:owned-chat:owned-rule","title":"Owned rule","text":"Hi git status"})
        ]
    );
    let journal = fixture.runtime.service().store().journal(0.);
    assert_eq!(journal.len(), 1);
    assert_eq!(journal[0]["decision"], "log");
    assert_eq!(journal[0]["command"], "git status");
    fixture.runtime.shutdown_blocking().unwrap();
    assert_eq!(fixture.runtime.task_count(), 0);
}
#[tokio::test]
async fn blocking_calls_reject_nested_tokio_and_shutdown_closes_before_poll() {
    let fixture = Fixture::new(None);
    let cwd = fixture.cwd();
    assert!(
        fixture
            .runtime
            .fire_blocking(
                "PreToolUse",
                &json!({}),
                fixture.context(&cwd, Arc::new(AtomicBool::new(false)))
            )
            .is_err()
    );
    let shutdown = fixture.runtime.shutdown();
    assert!(
        fixture
            .runtime
            .fire(
                "PreToolUse",
                &json!({}),
                fixture.context(&cwd, Arc::new(AtomicBool::new(false)))
            )
            .await
            .is_err()
    );
    drop(shutdown);
    fixture.runtime.shutdown().await;
}
fn stalled_peer() -> (String, Arc<AtomicBool>, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/owned", listener.local_addr().unwrap());
    let entered = Arc::new(AtomicBool::new(false));
    let accepted = entered.clone();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = vec![];
        let mut buf = [0; 4096];
        let head = loop {
            let n = stream.read(&mut buf).unwrap();
            assert_ne!(n, 0);
            bytes.extend_from_slice(&buf[..n]);
            if let Some(at) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                break at + 4;
            }
        };
        let header = String::from_utf8_lossy(&bytes[..head]);
        let length = header
            .lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
            .unwrap()
            .1
            .trim()
            .parse::<usize>()
            .unwrap();
        while bytes.len() < head + length {
            let n = stream.read(&mut buf).unwrap();
            assert_ne!(n, 0);
            bytes.extend_from_slice(&buf[..n]);
        }
        stream
            .write_all(b"HTTP/1.1 200 Owned\r\nContent-Length: 9999999\r\n\r\n{\"continue\":true}")
            .unwrap();
        accepted.store(true, Ordering::Release);
        assert_eq!(
            stream.read(&mut buf).unwrap(),
            0,
            "owned HTTP transport must close on shutdown"
        );
    });
    (url, entered, thread)
}
#[test]
fn stalled_async_http_survives_turn_end_then_blocking_shutdown_closes_transport() {
    let fixture = Fixture::new(None);
    let (url, accepted, peer) = stalled_peer();
    fixture.rules(vec![
        json!({"type":"http","url":url,"async":true,"timeout":5}),
    ]);
    let cwd = fixture.cwd();
    let turn = Arc::new(AtomicBool::new(false));
    fixture
        .runtime
        .fire_blocking(
            "PreToolUse",
            &json!({}),
            fixture.context(&cwd, turn.clone()),
        )
        .unwrap();
    turn.store(true, Ordering::Release);
    let until = Instant::now() + Duration::from_secs(3);
    while !accepted.load(Ordering::Acquire) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(accepted.load(Ordering::Acquire));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(fixture.runtime.task_count(), 1);
    assert!(!peer.is_finished());
    fixture.runtime.shutdown_blocking().unwrap();
    peer.join().unwrap();
    assert_eq!(fixture.runtime.task_count(), 0);
}
#[tokio::test]
async fn nonawaited_events_keep_owned_sync_http_and_shutdown_without_joining_themselves() {
    let fixture = Fixture::new(None);
    let (url, accepted, peer) = stalled_peer();
    fixture.runtime.service().write_user(&[
        json!({"id":"post","name":"Post compact","event":"PostCompact","then":[{"type":"http","url":url,"timeout":5}]}),
    ]).unwrap();
    let cwd = fixture.cwd();
    let turn = Arc::new(AtomicBool::new(false));
    fixture
        .runtime
        .start_event(
            "PostCompact",
            &json!({"trigger":"auto"}),
            fixture.context(&cwd, turn),
        )
        .unwrap();
    // Returning from admission must not await the response or borrow these facts.
    let until = Instant::now() + Duration::from_secs(3);
    while !accepted.load(Ordering::Acquire) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(accepted.load(Ordering::Acquire));
    assert!(!peer.is_finished());
    assert_eq!(fixture.runtime.task_count(), 2); // event + its synchronous effect
    tokio::time::timeout(Duration::from_secs(3), fixture.runtime.shutdown())
        .await
        .unwrap();
    peer.join().unwrap();
    assert_eq!(fixture.runtime.task_count(), 0);
    assert!(
        fixture
            .runtime
            .start_event(
                "PostCompact",
                &json!({}),
                fixture.context(&cwd, Arc::new(AtomicBool::new(false)))
            )
            .is_err()
    );
}

#[tokio::test]
async fn owned_events_copy_context_and_completed_events_are_reaped_by_later_fires() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let received = seen.clone();
    let fixture = Fixture::new(Some(Arc::new(move |notice| {
        received.lock().unwrap().push(notice.key);
        Ok(())
    })));
    fixture.runtime.service().write_user(&[
        json!({"id":"post","name":"Post compact","event":"PostCompact","then":[{"type":"notify","text":"Owned"}]}),
    ]).unwrap();
    {
        let cwd = fixture.cwd();
        fixture
            .runtime
            .start_event(
                "PostCompact",
                &json!({}),
                fixture.context(&cwd, Arc::new(AtomicBool::new(false))),
            )
            .unwrap();
    }
    let until = Instant::now() + Duration::from_secs(2);
    while seen.lock().unwrap().is_empty() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(*seen.lock().unwrap(), vec!["rule:owned-chat:post"]);
    // Notification runs before the event future returns, so explicitly await reaping.
    while fixture.runtime.task_count() > 0 && Instant::now() < until {
        fixture.runtime.reap_events_finished().await.unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(fixture.runtime.task_count(), 0);
    fixture.runtime.shutdown().await;
}

#[test]
fn owned_event_observer_delivers_once_without_a_new_effect_owner() {
    let fixture = Fixture::new(None);
    fixture.rules(vec![json!({"type":"context","text":"Observed"})]);
    let cwd = fixture.cwd();
    let (tx, rx) = std::sync::mpsc::channel();
    fixture
        .runtime
        .start_event_with(
            "PreToolUse",
            &json!({}),
            fixture.context(&cwd, Arc::new(AtomicBool::new(false))),
            move |result| {
                let _ = tx.send(result);
            },
        )
        .unwrap();
    let got = rx
        .recv_timeout(Duration::from_secs(3))
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(got.outcome.context, ["Observed"]);
    assert!(rx.try_recv().is_err());
    fixture.runtime.shutdown_blocking().unwrap();
    assert_eq!(fixture.runtime.task_count(), 0);
}

#[tokio::test]
async fn observed_event_shutdown_cancels_transport_and_delivers_error_before_joining() {
    let fixture = Fixture::new(None);
    let (url, accepted, peer) = stalled_peer();
    fixture.rules(vec![json!({"type":"http","url":url,"timeout":5})]);
    let cwd = fixture.cwd();
    let (tx, rx) = std::sync::mpsc::channel();
    fixture
        .runtime
        .start_event_with(
            "PreToolUse",
            &json!({}),
            fixture.context(&cwd, Arc::new(AtomicBool::new(false))),
            move |result| {
                let _ = tx.send(result);
            },
        )
        .unwrap();
    let until = Instant::now() + Duration::from_secs(3);
    while !accepted.load(Ordering::Acquire) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(accepted.load(Ordering::Acquire));
    tokio::time::timeout(Duration::from_secs(3), fixture.runtime.shutdown())
        .await
        .unwrap();
    peer.join().unwrap();
    assert!(rx.try_recv().unwrap().is_err());
    assert!(!fixture.runtime.diagnostics().is_empty());
    assert_eq!(fixture.runtime.task_count(), 0);
}

#[tokio::test]
async fn authoring_work_is_retained_cancelled_and_joined_without_entity_drop() {
    for shutdown in [false, true] {
        let fixture = Fixture::new(None);
        let started = Arc::new(AtomicBool::new(false));
        let entered = started.clone();
        let dropped = Arc::new(AtomicBool::new(false));
        let finished = dropped.clone();
        let external = Arc::new(AtomicBool::new(false));
        let mut work = Box::pin(fixture.runtime.work(external.clone(), move |cancel| {
            entered.store(true, Ordering::Release);
            Box::pin(Pending {
                cancel,
                dropped: finished,
            })
        }));
        while !started.load(Ordering::Acquire) {
            tokio::select! {_=&mut work=>panic!("work unexpectedly completed"),_=tokio::time::sleep(Duration::from_millis(1))=>{}}
        }
        assert_eq!(fixture.runtime.task_count(), 1);
        if shutdown {
            fixture.runtime.begin_shutdown();
        } else {
            external.store(true, Ordering::Release);
        }
        assert!(work.await.is_err());
        fixture.runtime.shutdown().await;
        assert!(dropped.load(Ordering::Acquire));
        assert_eq!(fixture.runtime.task_count(), 0);
    }
}

#[test]
fn authoring_blocking_wrapper_rejects_closed_and_cancelled_work_before_callback() {
    let fixture = Fixture::new(None);
    let cancel = Arc::new(AtomicBool::new(false));
    assert_eq!(
        fixture
            .runtime
            .work_blocking(cancel.clone(), |_| Box::pin(async {
                Ok(json!({"rule":"owned"}))
            }))
            .unwrap(),
        json!({"rule":"owned"})
    );
    cancel.store(true, Ordering::Release);
    assert!(
        fixture
            .runtime
            .work_blocking(cancel, |_| panic!("cancelled admission"))
            .is_err()
    );
    fixture.runtime.begin_shutdown();
    assert!(
        fixture
            .runtime
            .work_blocking(Arc::new(AtomicBool::new(false)), |_| panic!(
                "closed admission"
            ))
            .is_err()
    );
    fixture.runtime.shutdown_blocking().unwrap();
}

#[tokio::test]
async fn dropping_authoring_waiter_cancels_work_but_registry_keeps_its_handle() {
    let fixture = Fixture::new(None);
    let started = Arc::new(AtomicBool::new(false));
    let entered = started.clone();
    let dropped = Arc::new(AtomicBool::new(false));
    let finished = dropped.clone();
    let mut work = Box::pin(fixture.runtime.work(
        Arc::new(AtomicBool::new(false)),
        move |cancel| {
            entered.store(true, Ordering::Release);
            Box::pin(Pending {
                cancel,
                dropped: finished,
            })
        },
    ));
    while !started.load(Ordering::Acquire) {
        tokio::select! {_=&mut work=>panic!("unexpected completion"),_=tokio::time::sleep(Duration::from_millis(1))=>{}}
    }
    drop(work);
    assert_eq!(fixture.runtime.task_count(), 1);
    fixture.runtime.shutdown().await;
    assert!(dropped.load(Ordering::Acquire));
    assert_eq!(fixture.runtime.task_count(), 0);
}

#[tokio::test]
async fn dropped_shutdown_restores_owned_event_handles_until_cleanup_finishes() {
    let fixture = Fixture::new(None);
    fixture.rules(vec![
        json!({"type":"prompt","prompt":"owned event pending"}),
    ]);
    let cwd = fixture.cwd();
    let started = Arc::new(AtomicBool::new(false));
    let entered = started.clone();
    let cleanup = Arc::new(AtomicBool::new(false));
    let dropping = cleanup.clone();
    let release = Arc::new(AtomicBool::new(false));
    let released = release.clone();
    let _guard = Release(release.clone());
    let mut context = fixture.context(&cwd, Arc::new(AtomicBool::new(false)));
    context.prompt = Some(Arc::new(move |request| {
        entered.store(true, Ordering::Release);
        Box::pin(CleanupPending {
            cancel: request.cancel,
            entered: dropping.clone(),
            release: released.clone(),
        })
    }));
    fixture
        .runtime
        .start_event("PreToolUse", &json!({}), context)
        .unwrap();
    let until = Instant::now() + Duration::from_secs(2);
    while !started.load(Ordering::Acquire) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    assert!(started.load(Ordering::Acquire));
    let mut shutdown = Box::pin(fixture.runtime.shutdown());
    while !cleanup.load(Ordering::Acquire) && Instant::now() < until {
        tokio::select! {_=&mut shutdown=>panic!("cleanup still owns the callback"),_=tokio::time::sleep(Duration::from_millis(1))=>{}}
    }
    assert!(cleanup.load(Ordering::Acquire));
    drop(shutdown);
    assert_eq!(fixture.runtime.task_count(), 2); // event plus blocked effect
    release.store(true, Ordering::Release);
    tokio::time::timeout(Duration::from_secs(2), fixture.runtime.shutdown())
        .await
        .unwrap();
    assert_eq!(fixture.runtime.task_count(), 0);
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn dropping_sync_fire_cancels_but_retains_child_task_until_joined() {
    let fixture = Fixture::new(None);
    let marker = fixture.root.join("sync-child");
    fixture.rules(vec![child("wait", &marker, false)]);
    let cwd = fixture.cwd();
    let facts = json!({});
    let mut fire = Box::pin(fixture.runtime.fire(
        "PreToolUse",
        &facts,
        fixture.context(&cwd, Arc::new(AtomicBool::new(false))),
    ));
    let until = Instant::now() + Duration::from_secs(3);
    while !marker.exists() && Instant::now() < until {
        tokio::select! {_=&mut fire=>panic!("sync child unexpectedly finished"),_=tokio::time::sleep(Duration::from_millis(5))=>{}}
    }
    let pid = fs::read_to_string(marker).unwrap().parse::<u32>().unwrap();
    drop(fire);
    assert_eq!(fixture.runtime.task_count(), 1);
    fixture.runtime.shutdown().await;
    gone(pid).await;
    assert_eq!(fixture.runtime.task_count(), 0);
}
struct CleanupPending {
    cancel: Arc<AtomicBool>,
    entered: Arc<AtomicBool>,
    release: Arc<AtomicBool>,
}
impl Future for CleanupPending {
    type Output = anyhow::Result<Value>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Pending
    }
}
impl Drop for CleanupPending {
    fn drop(&mut self) {
        assert!(self.cancel.load(Ordering::Acquire));
        self.entered.store(true, Ordering::Release);
        let until = Instant::now() + Duration::from_secs(3);
        while !self.release.load(Ordering::Acquire) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
struct Release(Arc<AtomicBool>);
impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}
#[tokio::test]
async fn dropped_shutdown_future_returns_unjoined_handles_to_closed_registry() {
    let fixture = Fixture::new(None);
    fixture.rules(vec![json!({"type":"prompt","prompt":"owned pending"})]);
    let cwd = fixture.cwd();
    let started = Arc::new(AtomicBool::new(false));
    let cleanup = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let _release_guard = Release(release.clone());
    let seen = started.clone();
    let dropping = cleanup.clone();
    let released = release.clone();
    let callback: Prompt = Arc::new(move |request| {
        seen.store(true, Ordering::Release);
        Box::pin(CleanupPending {
            cancel: request.cancel,
            entered: dropping.clone(),
            release: released.clone(),
        })
    });
    let mut context = fixture.context(&cwd, Arc::new(AtomicBool::new(false)));
    context.prompt = Some(callback);
    let facts = json!({});
    let mut fire = Box::pin(fixture.runtime.fire("PreToolUse", &facts, context));
    while !started.load(Ordering::Acquire) {
        tokio::select! {_=&mut fire=>panic!("prompt unexpectedly completed"),_=tokio::time::sleep(Duration::from_millis(1))=>{}}
    }
    let mut shutdown = Box::pin(fixture.runtime.shutdown());
    let until = Instant::now() + Duration::from_secs(2);
    while !cleanup.load(Ordering::Acquire) && Instant::now() < until {
        tokio::select! {_=&mut shutdown=>panic!("cleanup must be retained until released"),_=tokio::time::sleep(Duration::from_millis(1))=>{}}
    }
    assert!(cleanup.load(Ordering::Acquire));
    drop(shutdown);
    assert_eq!(fixture.runtime.task_count(), 1);
    release.store(true, Ordering::Release);
    fixture.runtime.shutdown().await;
    assert_eq!(fixture.runtime.task_count(), 0);
    assert!(fire.await.is_err());
}
#[tokio::test]
async fn prompt_deadline_stops_owned_work_and_keeps_source_failed_verdict() {
    let fixture = Fixture::new(None);
    fixture.rules(vec![
        json!({"type":"prompt","prompt":"owned pending","timeout":1,"onFailure":"block"}),
    ]);
    let cwd = fixture.cwd();
    let dropped = Arc::new(AtomicBool::new(false));
    let seen = dropped.clone();
    let mut context = fixture.context(&cwd, Arc::new(AtomicBool::new(false)));
    context.prompt = Some(Arc::new(move |request| {
        Box::pin(Pending {
            cancel: request.cancel,
            dropped: seen.clone(),
        })
    }));
    let result = fixture
        .runtime
        .fire("PreToolUse", &json!({}), context)
        .await
        .unwrap()
        .unwrap();
    assert!(result.outcome.decision.is_none());
    assert_eq!(
        result.outcome.failed,
        vec![json!("the model gave no answer that can be read")]
    );
    assert!(dropped.load(Ordering::Acquire));
    fixture.runtime.shutdown().await;
}
