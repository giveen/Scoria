use scoria::helpers::runtime::{self, Report, Runtime, Session};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
struct Probe(Arc<AtomicUsize>);
impl Drop for Probe {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::AcqRel);
    }
}
type Started = mpsc::UnboundedReceiver<(Session, oneshot::Sender<Report>)>;
fn fixture() -> (Runtime, Started, Arc<AtomicUsize>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let dropped = Arc::new(AtomicUsize::new(0));
    let seen = dropped.clone();
    let runner: runtime::Runner = Arc::new(move |session| {
        let tx = tx.clone();
        let seen = seen.clone();
        Box::pin(async move {
            let _probe = Probe(seen);
            let (done, wait) = oneshot::channel();
            tx.send((session, done))
                .map_err(|_| anyhow::anyhow!("fixture receiver closed"))?;
            Ok(wait.await?)
        })
    });
    (Runtime::new(runner, Arc::new(|| 10000)), rx, dropped)
}
async fn started(rx: &mut Started) -> (Session, oneshot::Sender<Report>) {
    tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap()
}
async fn until(mut check: impl FnMut() -> bool) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while !check() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn four_helpers_survive_parent_end_and_parent_wait_cancel_then_report_once() {
    let (runtime, mut rx, dropped) = fixture();
    let handle = runtime.conversation("owned-main", &[]).unwrap();
    let parent = AtomicBool::new(false);
    let mut running = vec![];
    for n in 0..4 {
        let reply = runtime
            .execute(
                &handle,
                "spawn_agent",
                &json!({"task_name":format!("Part {n}"),"message":"Only owned fixture state"}),
                &parent,
            )
            .await
            .unwrap();
        assert!(reply.contains("started."));
        running.push(started(&mut rx).await);
    }
    let fifth = runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"Fifth","message":"Never admitted"}),
            &parent,
        )
        .await
        .unwrap();
    assert!(fifth.starts_with("Error: 4 helpers are at work already"));
    assert_eq!(runtime.task_count(), 4);
    runtime.end_turn(&handle).unwrap();
    parent.store(true, Ordering::Release);
    let cancelled = runtime
        .execute(&handle, "wait_agent", &json!({}), &parent)
        .await
        .unwrap();
    assert!(!cancelled.is_empty());
    assert!(
        runtime
            .stored(&handle)
            .unwrap()
            .iter()
            .all(|helper| helper["state"] == "working")
    );
    assert_eq!(dropped.load(Ordering::Acquire), 0);
    parent.store(false, Ordering::Release);
    let (session, release) = running.remove(0);
    assert_eq!(session.chat().unwrap(), "owned-main");
    session
        .observe("Read", "owned.txt", &["owned.txt".into()])
        .unwrap();
    session
        .append(json!({"role":"assistant","content":"Observed report","opaque":{"keep":true}}))
        .unwrap();
    release
        .send(Report {
            final_text: Some("Observed report".into()),
        })
        .unwrap();
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "done").await;
    let report = runtime
        .execute(&handle, "wait_agent", &json!({}), &parent)
        .await
        .unwrap();
    assert!(report.contains(
        "Helper “Part 0” finished. Its report:\nObserved report\nFiles it changed: owned.txt."
    ));
    assert!(report.contains("Still at work:"));
    assert!(runtime.news(&handle).unwrap().is_empty());
    runtime.shutdown().await.unwrap();
    assert_eq!(runtime.task_count(), 0);
    assert_eq!(dropped.load(Ordering::Acquire), 4);
    assert!(
        runtime
            .stored(&handle)
            .unwrap()
            .iter()
            .skip(1)
            .all(|helper| helper["state"] == "stopped" && helper["stoppedBy"] == "restart")
    );
    assert!(
        runtime
            .execute(
                &handle,
                "spawn_agent",
                &json!({"task_name":"Closed","message":"Never"}),
                &parent
            )
            .await
            .is_err()
    );
}
#[tokio::test]
async fn inbox_is_delivered_at_boundaries_stop_resume_keeps_history_and_rejects_old_generation() {
    let (runtime, mut rx, _) = fixture();
    let handle = runtime.conversation("owned-resume", &[]).unwrap();
    let parent = AtomicBool::new(false);
    runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"Owned part","message":"Original task"}),
            &parent,
        )
        .await
        .unwrap();
    let (old, _old_release) = started(&mut rx).await;
    old.append(json!({"role":"assistant","content":"Original report","custom":{"keep":true}}))
        .unwrap();
    old.observe("Read", "original.txt", &["original.txt".into()])
        .unwrap();
    let reply = runtime
        .execute(
            &handle,
            "send_message",
            &json!({"target":"OWNED\tPART","message":"Agent correction"}),
            &parent,
        )
        .await
        .unwrap();
    assert!(reply.starts_with("Sent:"));
    assert!(runtime.tell(&handle, "h1", "User correction").unwrap());
    let inbox = old.inbox().unwrap();
    assert_eq!(inbox.len(), 2);
    assert!(
        inbox[0]["content"]
            .as_str()
            .unwrap()
            .starts_with("A message from the main agent:")
    );
    assert!(
        inbox[1]["content"]
            .as_str()
            .unwrap()
            .contains("user wrote to you directly")
    );
    for message in inbox {
        old.append(message).unwrap();
    }
    runtime
        .execute(&handle, "interrupt_agent", &json!({"target":"h1"}), &parent)
        .await
        .unwrap();
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "stopped").await;
    assert!(
        runtime
            .news(&handle)
            .unwrap()
            .contains("was stopped by you")
    );
    runtime
        .execute(
            &handle,
            "send_message",
            &json!({"target":"h1","message":"Resume from where it stopped"}),
            &parent,
        )
        .await
        .unwrap();
    let (new, release) = started(&mut rx).await;
    old.cancel.store(false, Ordering::Release);
    assert!(
        old.append(json!({"role":"assistant","content":"STALE"}))
            .is_err()
    );
    let messages = new.messages().unwrap();
    assert!(
        messages
            .iter()
            .any(|message| message["custom"]["keep"] == true)
    );
    assert!(messages.iter().any(|message| {
        message["content"]
            .as_str()
            .is_some_and(|text| text.contains("stopped before you finished, by the main agent"))
    }));
    assert_eq!(new.id(), "h1");
    release
        .send(Report {
            final_text: Some("Resumed final".into()),
        })
        .unwrap();
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "done").await;
    let saved = runtime.stored(&handle).unwrap();
    assert_eq!(saved[0]["files"], json!(["original.txt"]));
    assert!(!saved[0].to_string().contains("STALE"));
    runtime.shutdown().await.unwrap();
}
#[tokio::test]
async fn wait_releases_on_new_main_message_and_revoke_or_foreign_owner_never_admits() {
    let (runtime, mut rx, _) = fixture();
    let handle = runtime.conversation("owned-wait", &[]).unwrap();
    let parent = Arc::new(AtomicBool::new(false));
    runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"Waiting","message":"Owned wait"}),
            &parent,
        )
        .await
        .unwrap();
    let (session, _release) = started(&mut rx).await;
    let args = json!({"timeout_seconds":5});
    let wait = runtime.execute(&handle, "wait_agent", &args, &parent);
    tokio::pin!(wait);
    std::future::poll_fn(|cx| match std::future::Future::poll(wait.as_mut(), cx) {
        std::task::Poll::Pending => std::task::Poll::Ready(()),
        std::task::Poll::Ready(result) => panic!("Wait returned before a wake: {result:?}"),
    })
    .await;
    runtime.release_wait(&handle).unwrap();
    let answer = tokio::time::timeout(Duration::from_secs(1), wait)
        .await
        .unwrap()
        .unwrap();
    assert!(answer.contains("Still at work:"));
    assert!(!session.cancel.load(Ordering::Acquire));
    let (other, _, _) = fixture();
    assert!(
        other
            .execute(&handle, "list_agents", &json!({}), &parent)
            .await
            .is_err()
    );
    runtime.revoke(&handle).unwrap();
    assert!(runtime.stored(&handle).is_err());
    assert!(
        runtime
            .execute(
                &handle,
                "spawn_agent",
                &json!({"task_name":"Stale","message":"Never admitted"}),
                &parent
            )
            .await
            .is_err()
    );
    until(|| session.cancel.load(Ordering::Acquire)).await;
    assert!(
        session
            .append(json!({"role":"assistant","content":"stale"}))
            .is_err()
    );
    runtime.shutdown().await.unwrap();
    other.shutdown().await.unwrap();
}
#[tokio::test]
async fn new_factory_only_affects_subsequent_launches_and_conversations_stay_separate() {
    let (runtime, mut rx, _) = fixture();
    let handle = runtime.conversation("first-chat", &[]).unwrap();
    let second = runtime.conversation("second-chat", &[]).unwrap();
    let parent = AtomicBool::new(false);
    runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"First","message":"Initial factory"}),
            &parent,
        )
        .await
        .unwrap();
    let (old, release) = started(&mut rx).await;
    runtime
        .set_runner(
            &handle,
            Arc::new(|session| {
                Box::pin(async move {
                    assert_eq!(session.chat().unwrap(), "first-chat");
                    Ok(Report {
                        final_text: Some("New factory".into()),
                    })
                })
            }),
        )
        .unwrap();
    release
        .send(Report {
            final_text: Some("Old factory retained".into()),
        })
        .unwrap();
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "done").await;
    assert_eq!(
        runtime.stored(&handle).unwrap()[0]["final"],
        "Old factory retained"
    );
    runtime
        .execute(
            &handle,
            "send_message",
            &json!({"target":"h1","message":"Run with current config"}),
            &parent,
        )
        .await
        .unwrap();
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "done").await;
    assert_eq!(runtime.stored(&handle).unwrap()[0]["final"], "New factory");
    assert!(
        old.append(json!({"role":"assistant","content":"OLD OVERWRITE"}))
            .is_err()
    );
    runtime
        .execute(
            &second,
            "spawn_agent",
            &json!({"task_name":"Second","message":"Separate factory"}),
            &parent,
        )
        .await
        .unwrap();
    let (other, release) = started(&mut rx).await;
    assert_eq!(other.id(), "h1");
    assert_eq!(other.chat().unwrap(), "second-chat");
    release.send(Report::default()).unwrap();
    runtime.shutdown().await.unwrap();
}
#[tokio::test]
async fn runner_panics_become_reports_and_drop_owns_cancellation_without_parent_turn() {
    let drops = Arc::new(AtomicUsize::new(0));
    let captured = drops.clone();
    let runtime = Runtime::new(
        Arc::new(move |_| {
            let captured = captured.clone();
            Box::pin(async move {
                let _probe = Probe(captured);
                panic!("owned fixture panic");
            })
        }),
        Arc::new(|| 10000),
    );
    let handle = runtime.conversation("panic", &[]).unwrap();
    runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"Panic","message":"Owned panic"}),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    until(|| runtime.stored(&handle).unwrap()[0]["state"] == "failed").await;
    assert_eq!(drops.load(Ordering::Acquire), 1);
    assert!(
        runtime
            .news(&handle)
            .unwrap()
            .contains("could not go on: Helper runner panicked.")
    );
    runtime.shutdown().await.unwrap();
    let (runtime, mut rx, dropped) = fixture();
    let handle = runtime.conversation("drop", &[]).unwrap();
    runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"Drop","message":"Owned lifetime"}),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    let (session, _release) = started(&mut rx).await;
    drop(runtime);
    until(|| dropped.load(Ordering::Acquire) == 1).await;
    assert!(session.cancel.load(Ordering::Acquire));
    assert!(session.messages().is_err());
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn shutdown_cancels_and_reaps_a_real_owned_child_through_existing_commands() {
    use scoria::commands::{Commands, RawProcess};
    let root = std::env::temp_dir().join(format!("scoria-helper-child-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    let script = root.join("owned.py");
    std::fs::write(&script,"import os,time\nfrom pathlib import Path\nPath('pid').write_text(str(os.getpid()))\nwhile True:time.sleep(.05)\n").unwrap();
    let commands = Commands::default();
    let executor = commands.clone();
    let cwd = root.clone();
    let runtime = Runtime::new(
        Arc::new(move |session| {
            let commands = executor.clone();
            let cwd = cwd.clone();
            let script = script.clone();
            Box::pin(async move {
                commands
                    .capture(
                        RawProcess {
                            executable: "/usr/bin/python3".into(),
                            args: vec![script.into_os_string()],
                            cwd,
                            environment: Default::default(),
                            input: vec![],
                            seconds: 120.,
                        },
                        true,
                        &session.cancel,
                    )
                    .await?;
                Ok(Report::default())
            })
        }),
        Arc::new(|| 10000),
    );
    let handle = runtime.conversation("owned-process", &[]).unwrap();
    runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"Child","message":"Owned process fixture"}),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    until(|| root.join("pid").exists()).await;
    let pid = std::fs::read_to_string(root.join("pid"))
        .unwrap()
        .parse::<u32>()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), runtime.shutdown())
        .await
        .unwrap()
        .unwrap();
    commands.shutdown().await;
    until(|| !std::path::Path::new(&format!("/proc/{pid}")).exists()).await;
    assert_eq!(runtime.task_count(), 0);
    assert_eq!(runtime.stored(&handle).unwrap()[0]["state"], "stopped");
    std::fs::remove_dir_all(root).unwrap();
}
#[tokio::test]
async fn shutdown_drops_stalled_owned_http_and_joins_its_reader() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/owned", listener.local_addr().unwrap());
    let (ready_tx, ready_rx) = oneshot::channel();
    let peer = std::thread::spawn(move || {
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        let mut socket = loop {
            match listener.accept() {
                Ok((socket, _)) => break socket,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("{error}"),
            }
        };
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = vec![];
        let mut bytes = [0; 1024];
        while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
            let n = socket.read(&mut bytes).unwrap();
            assert!(n > 0);
            request.extend_from_slice(&bytes[..n]);
        }
        socket
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100000\r\nConnection: close\r\n\r\n{")
            .unwrap();
        ready_tx.send(()).unwrap();
        match socket.read(&mut bytes) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ) => {}
            other => panic!("Owned HTTP reader remained open: {other:?}"),
        }
    });
    let runtime = Runtime::new(
        Arc::new(move |_| {
            let url = url.clone();
            Box::pin(async move {
                let client = reqwest::Client::builder().no_proxy().build()?;
                let response = client.get(url).send().await?;
                let _body = response.bytes().await?;
                Ok(Report::default())
            })
        }),
        Arc::new(|| 10000),
    );
    let handle = runtime.conversation("owned-http", &[]).unwrap();
    runtime
        .execute(
            &handle,
            "spawn_agent",
            &json!({"task_name":"Reader","message":"Owned HTTP fixture"}),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), ready_rx)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), runtime.shutdown())
        .await
        .unwrap()
        .unwrap();
    peer.join().unwrap();
    assert_eq!(runtime.task_count(), 0);
    assert_eq!(runtime.stored(&handle).unwrap()[0]["state"], "stopped");
}
