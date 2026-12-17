use scoria::{
    routines::{BeginResult, ChatAvailability, Clock, RoutineRule, RoutineService, RunStatus},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};

struct ManualClock(AtomicI64);
impl Clock for ManualClock {
    fn now_ms(&self) -> i64 {
        self.0.load(Ordering::Acquire)
    }
}
impl ManualClock {
    fn set(&self, now: i64) {
        self.0.store(now, Ordering::Release);
    }
}
struct Fixture {
    root: PathBuf,
    store: Store,
    clock: Arc<ManualClock>,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-routines-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.join("store"));
        Self {
            root,
            store,
            clock: Arc::new(ManualClock(AtomicI64::new(ms("2026-12-16T09:01:00Z")))),
        }
    }
    fn service(&self) -> RoutineService {
        RoutineService::with_clock(self.store.clone(), self.clock.clone(), "UTC").unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn ms(text: &str) -> i64 {
    chrono::DateTime::parse_from_rfc3339(text)
        .unwrap()
        .timestamp_millis()
}
fn data(rule: Value, chat: &str) -> Value {
    json!({"text":"A scheduled native task","chat":chat,"rule":rule})
}

#[test]
fn clean_and_next_match_actual_original_rules_across_dst_month_ends_and_intervals() {
    let f = Fixture::new();
    fs::create_dir_all(&f.root).unwrap();
    let script = f.root.join("rule-reference.cjs");
    let module =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/settings/routine-rule.js");
    fs::write(&script,r#"const rule=require(process.argv[2]);let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>{const x=JSON.parse(input),clean=rule.clean(x.rule,x.now);process.stdout.write(JSON.stringify({clean,next:rule.next(clean,x.after)}))});"#).unwrap();
    let cases = [
        (
            "UTC",
            json!({"kind":"once","in_minutes":12.2}),
            "2026-12-16T09:01:30Z",
        ),
        (
            "UTC",
            json!({"kind":"once","at":"2026-12-17T12:00:45Z"}),
            "2026-12-16T09:01:00Z",
        ),
        (
            "UTC",
            json!({"kind":"every","minutes":3,"days":["mon","wed","fri",3,8]}),
            "2026-12-16T09:01:00Z",
        ),
        (
            "America/Boise",
            json!({"kind":"every","minutes":17,"days":["mon","fri"],"from":"09:00","to":"17:00"}),
            "2026-12-16T09:01:00Z",
        ),
        (
            "UTC",
            json!({"kind":"every","minutes":99999,"from":"22:00","to":"08:00"}),
            "2026-12-16T23:59:00Z",
        ),
        (
            "UTC",
            json!({"kind":"monthly","day":31,"time":"09:30"}),
            "2026-04-01T12:00:00Z",
        ),
        (
            "America/New_York",
            json!({"kind":"daily","time":"02:30"}),
            "2026-03-08T06:50:00Z",
        ),
        (
            "America/New_York",
            json!({"kind":"weekly","days":["sun"],"time":"01:30"}),
            "2026-11-01T04:45:00Z",
        ),
        (
            "America/New_York",
            json!({"kind":"every","minutes":20,"from":"01:00","to":"04:00"}),
            "2026-03-08T06:45:00Z",
        ),
        (
            "UTC",
            json!({"kind":"daily","time":"9:7"}),
            "2026-12-16T09:01:00Z",
        ),
    ];
    for (zone, rule, after) in cases {
        let now = ms(after);
        let mut child = Command::new("node")
            .arg(&script)
            .arg(&module)
            .env("TZ", zone)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(
                json!({"rule":rule,"now":now,"after":now})
                    .to_string()
                    .as_bytes(),
            )
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
        let native = RoutineRule::clean(&rule, now, &json!(zone));
        if expected["clean"].is_null() {
            assert!(native.is_err(), "{rule}");
        } else {
            let native = native.unwrap();
            assert_eq!(
                serde_json::to_value(&native).unwrap(),
                expected["clean"],
                "{zone} {rule}"
            );
            assert_eq!(
                native.next_after(now, &json!(zone)).unwrap(),
                expected["next"].as_i64().unwrap(),
                "{zone} {rule}"
            );
        }
    }
}

#[test]
fn one_shot_claim_is_durable_and_finishing_or_restarting_never_replays_it() {
    let f = Fixture::new();
    let service = f.service();
    let now = f.clock.now_ms();
    let item = service
        .add(data(json!({"kind":"once","at":now+90000}), "chat-one"))
        .unwrap();
    assert!(service.claim_due().unwrap().is_empty());
    f.clock.set(now + 60000);
    let ticket = service.claim_due().unwrap().pop().unwrap();
    assert!(service.claim_due().unwrap().is_empty());
    let saved = service.list().unwrap();
    assert_eq!(saved[0].id, item.id);
    assert_eq!(saved[0].next, 0);
    assert_eq!(saved[0].runs, 1);
    let BeginResult::Started(run) = service.begin(&ticket, ChatAvailability::Ready).unwrap() else {
        panic!("Expected a new run")
    };
    let record = service
        .finish(&run, Ok(json!({"usage":{"total_tokens":2}})))
        .unwrap();
    assert_eq!(record.status, RunStatus::Success);
    assert!(matches!(
        service.begin(&ticket, ChatAvailability::Ready).unwrap(),
        BeginResult::Finished(_)
    ));
    drop(service);
    let restarted = f.service();
    assert!(restarted.claim_due().unwrap().is_empty());
    assert_eq!(restarted.records().unwrap()[0].status, RunStatus::Success);
}

#[test]
fn missed_periods_coalesce_and_independent_schedulers_claim_once() {
    let f = Fixture::new();
    let first = f.service();
    let second = f.service();
    let now = f.clock.now_ms();
    first
        .add(data(json!({"kind":"every","minutes":5}), "chat"))
        .unwrap();
    f.clock.set(now + 60 * 60000);
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| first.claim_due().unwrap());
        let b = scope.spawn(|| second.claim_due().unwrap());
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_eq!(a.len() + b.len(), 1);
    let item = &first.list().unwrap()[0];
    assert_eq!(item.runs, 1);
    assert!(item.next > f.clock.now_ms());
    assert!(first.claim_due().unwrap().is_empty());
}

#[test]
fn busy_chats_defer_without_overlap_and_locked_or_missing_chats_are_not_executed() {
    let f = Fixture::new();
    let service = f.service();
    let item = service
        .add(data(json!({"kind":"daily","time":"10:00"}), "chat"))
        .unwrap();
    let ticket = service.run_now(&item.id).unwrap();
    assert!(matches!(
        service.begin(&ticket, ChatAvailability::Busy).unwrap(),
        BeginResult::Deferred
    ));
    let BeginResult::Started(run) = service.begin(&ticket, ChatAvailability::Ready).unwrap() else {
        panic!("Expected run")
    };
    let another = service.run_now(&item.id).unwrap();
    assert!(matches!(
        service.begin(&another, ChatAvailability::Ready).unwrap(),
        BeginResult::Deferred
    ));
    assert!(service.begin(&ticket, ChatAvailability::Ready).is_err());
    service.finish(&run, Ok(json!({}))).unwrap();
    let BeginResult::Finished(skipped) = service.begin(&another, ChatAvailability::Locked).unwrap()
    else {
        panic!("Locked chats cannot run")
    };
    assert_eq!(skipped.status, RunStatus::Skipped);
    let missing = service.run_now(&item.id).unwrap();
    assert!(matches!(
        service.begin(&missing, ChatAvailability::Missing).unwrap(),
        BeginResult::Finished(_)
    ));
    assert!(service.list().unwrap().is_empty());
}

#[test]
fn cancelled_and_failed_runs_record_terminal_outcomes_without_moving_manual_schedule() {
    let f = Fixture::new();
    let service = f.service();
    let item = service
        .add(data(json!({"kind":"daily","time":"10:00"}), "chat"))
        .unwrap();
    service.update(&item.id, &json!({"paused":true})).unwrap();
    let ticket = service.run_now(&item.id).unwrap();
    assert_eq!(service.list().unwrap()[0].next, item.next);
    let BeginResult::Started(run) = service.begin(&ticket, ChatAvailability::Ready).unwrap() else {
        panic!("Expected manual run")
    };
    assert!(service.cancel(&ticket.id).unwrap());
    assert!(run.cancel.load(Ordering::Acquire));
    assert_eq!(
        service
            .finish(&run, Ok(json!({"ignored":true})))
            .unwrap()
            .status,
        RunStatus::Cancelled
    );
    let ticket = service.run_now(&item.id).unwrap();
    let BeginResult::Started(run) = service.begin(&ticket, ChatAvailability::Ready).unwrap() else {
        panic!("Expected run")
    };
    let record = service
        .finish(&run, Err(anyhow::anyhow!("Fixture provider failed")))
        .unwrap();
    assert_eq!(record.status, RunStatus::Error);
    assert!(record.error.unwrap().contains("Fixture provider failed"));
    assert_eq!(
        service.list().unwrap()[0].last_status,
        Some(RunStatus::Error)
    );
}

#[test]
fn abandoned_owner_is_interrupted_and_foreign_owner_cannot_finish_its_run() {
    let f = Fixture::new();
    let first = f.service();
    let item = first
        .add(data(json!({"kind":"daily","time":"10:00"}), "chat"))
        .unwrap();
    let ticket = first.run_now(&item.id).unwrap();
    let BeginResult::Started(run) = first.begin(&ticket, ChatAvailability::Ready).unwrap() else {
        panic!("Expected run")
    };
    let second = f.service();
    assert_eq!(second.recover_interrupted().unwrap(), 0);
    assert!(second.finish(&run, Ok(json!({}))).is_err());
    drop(first);
    assert!(run.cancel.load(Ordering::Acquire));
    assert_eq!(second.recover_interrupted().unwrap(), 1);
    assert_eq!(second.records().unwrap()[0].status, RunStatus::Interrupted);
    assert!(second.pending().unwrap().is_empty());
}

#[test]
fn validation_limits_unknown_fields_and_failed_updates_preserve_existing_data() {
    let f = Fixture::new();
    let service = f.service();
    let mut state = f.store.read("routines").unwrap().unwrap();
    state["futureField"] = json!({"keep":true});
    f.store.write("routines", &state).unwrap();
    let text = "🦆".repeat(1500);
    let mut entry = data(json!({"kind":"daily","time":"10:00"}), "chat");
    entry["text"] = json!(text);
    let item = service.add(entry).unwrap();
    assert_eq!(item.text.encode_utf16().count(), 2000);
    let before = f.store.read("routines").unwrap();
    assert!(service.update(&item.id, &json!({"text":""})).is_err());
    assert_eq!(f.store.read("routines").unwrap(), before);
    for n in 1..50 {
        service
            .add(data(
                json!({"kind":"daily","time":"10:00"}),
                &format!("chat-{n}"),
            ))
            .unwrap();
    }
    assert!(
        service
            .add(data(json!({"kind":"daily","time":"10:00"}), "too-many"))
            .is_err()
    );
    assert_eq!(service.list().unwrap().len(), 50);
    assert_eq!(
        f.store.read("routines").unwrap().unwrap()["futureField"]["keep"],
        true
    );
    assert!(
        service
            .add(data(
                json!({"kind":"once","at":f.clock.now_ms()-60000}),
                "past"
            ))
            .is_err()
    );
    assert!(
        RoutineRule::clean(&json!({"kind":"unknown"}), f.clock.now_ms(), &json!("UTC")).is_err()
    );
}

#[cfg(unix)]
#[test]
fn lock_symlinks_and_untrusted_owner_paths_are_rejected() {
    let f = Fixture::new();
    let service = f.service();
    let outside = f.root.join("outside");
    fs::write(&outside, "UNCHANGED").unwrap();
    let lock = f.store.root().join(".routines-scheduler.lock");
    fs::remove_file(&lock).unwrap();
    std::os::unix::fs::symlink(&outside, &lock).unwrap();
    assert!(
        service
            .add(data(json!({"kind":"daily","time":"10:00"}), "chat"))
            .is_err()
    );
    assert_eq!(fs::read_to_string(&outside).unwrap(), "UNCHANGED");
    fs::remove_file(lock).unwrap();
    let item = service
        .add(data(json!({"kind":"daily","time":"10:00"}), "chat"))
        .unwrap();
    service.run_now(&item.id).unwrap();
    let mut state = f.store.read("routines").unwrap().unwrap();
    state["nativeRuns"][0]["owner"] = json!("../../outside");
    f.store.write("routines", &state).unwrap();
    assert!(service.recover_interrupted().is_err());
    assert_eq!(fs::read_to_string(outside).unwrap(), "UNCHANGED");
}
