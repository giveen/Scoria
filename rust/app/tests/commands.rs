use scoria::commands::{self, Commands, Output};
use serde_json::{Value, json};
use std::{ffi::OsString, path::PathBuf, sync::atomic::AtomicBool};
#[cfg(target_os = "linux")]
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-commands-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(path.join("store")).unwrap();
        Self(path)
    }
    fn manager(&self) -> Commands {
        Commands::with_environment([
            (OsString::from("HOME"), self.0.as_os_str().to_owned()),
            (
                OsString::from("GIT_CONFIG_GLOBAL"),
                self.0.join("no-global-config").into_os_string(),
            ),
            (
                OsString::from("GIT_CONFIG_SYSTEM"),
                self.0.join("no-system-config").into_os_string(),
            ),
            (OsString::from("GIT_CONFIG_NOSYSTEM"), "1".into()),
        ])
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[test]
fn output_and_timeout_helpers_match_actual_source() {
    let outputs = json!([
        ["hello\r\nworld\n\n"],
        ["\u{1b}[31mred\u{1b}[0m\n", "old\rnew\r\n"],
        ["\u{1b}]0;title\u{7}abc"],
        ["é😀"],
        ["a".repeat(12000), "middle".repeat(6000), "z".repeat(18000)],
        ["100%\r\r"],
        ["keep\u{85}"],
        ["trim\u{feff}\u{2000}"]
    ]);
    let timeouts = json!([
        null,
        0,
        -1,
        1,
        1.5,
        120,
        901,
        "2",
        "",
        false,
        true,
        [],
        [3],
        {},
        "bad",
        "0x10",
        "0b10",
        "0o10",
        "Infinity",
        "inf",
        "\u{85}2",
        "\u{feff}2",
        [true],
        [[3]]
    ]);
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let result = std::process::Command::new("node")
        .arg(root.join("rust/app/tests/support/commands.cjs"))
        .arg(&root)
        .arg(json!({"outputs":outputs,"timeouts":timeouts}).to_string())
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reference: Value = serde_json::from_slice(&result.stdout).unwrap();
    for platform in ["win32", "darwin", "linux"] {
        assert_eq!(
            json!(commands::schemas_for(platform)),
            reference["schemas"][platform]
        );
    }
    for (chunks, expected) in outputs
        .as_array()
        .unwrap()
        .iter()
        .zip(reference["outputs"].as_array().unwrap())
    {
        let mut output = Output::default();
        for chunk in chunks.as_array().unwrap() {
            output.add(chunk.as_str().unwrap())
        }
        assert_eq!(output.text(), expected.as_str().unwrap());
    }
    for (input, expected) in timeouts
        .as_array()
        .unwrap()
        .iter()
        .zip(reference["timeouts"].as_array().unwrap())
    {
        assert_eq!(
            commands::timeout_seconds(input),
            expected.as_f64().unwrap(),
            "{input}"
        );
    }
}
#[test]
fn git_argv_is_never_interpreted_as_shell_code() {
    assert_eq!(
        commands::git_args(&json!("git commit -m 'a b' \"c d\" ; touch mine")).unwrap(),
        ["commit", "-m", "a b", "c d", ";", "touch", "mine"]
    );
    assert!(commands::git_args(&json!(["status", 2])).is_err());
    assert!(commands::git_args(&json!([])).is_err());
    assert!(commands::git_args(&json!(["git"])).is_err());
}
#[tokio::test]
async fn approval_and_private_workspace_checks_precede_all_effects() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = AtomicBool::new(false);
    assert!(
        manager
            .execute(
                commands::shell_name(),
                &json!({"command":"echo no > forbidden"}),
                &temp.0,
                &temp.0.join("store"),
                false,
                &cancel
            )
            .await
            .is_err()
    );
    assert!(!temp.0.join("forbidden").exists());
    assert!(
        manager
            .execute(
                commands::shell_name(),
                &json!({"command":"echo no"}),
                &temp.0.join("store"),
                &temp.0.join("store"),
                true,
                &cancel
            )
            .await
            .is_err()
    );
    let command = format!("echo '{}'", temp.0.join("store").display());
    assert!(
        manager
            .execute(
                commands::shell_name(),
                &json!({"command":command}),
                &temp.0,
                &temp.0.join("store"),
                true,
                &cancel
            )
            .await
            .is_err()
    );
    assert!(
        manager
            .execute(
                commands::shell_name(),
                &json!({"command":"echo no"}),
                std::path::Path::new("."),
                &temp.0.join("store"),
                true,
                &cancel
            )
            .await
            .is_err()
    );
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(temp.0.join("store"), temp.0.join("link")).unwrap();
        assert!(
            manager
                .execute(
                    commands::shell_name(),
                    &json!({"command":"echo no"}),
                    &temp.0.join("link"),
                    &temp.0.join("store"),
                    true,
                    &cancel
                )
                .await
                .is_err()
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn git_arguments_cannot_address_private_profile_literally_or_by_symlink() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = AtomicBool::new(false);
    std::os::unix::fs::symlink(temp.0.join("store"), temp.0.join("private-alias")).unwrap();
    for args in [
        json!([
            "diff",
            format!("--output={}/leak", temp.0.join("store").display())
        ]),
        json!(["-C", "private-alias", "status"]),
        json!(["diff", "--output=private-alias/new/file"]),
        json!(["diff", "--output=missing/../private-alias/file"]),
    ] {
        let error = manager
            .execute(
                "git",
                &json!({"args":args}),
                &temp.0,
                &temp.0.join("store"),
                true,
                &cancel,
            )
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("Application data is private"),
            "{args}: {error}"
        );
    }
    assert!(!temp.0.join("store/leak").exists());
    assert!(!temp.0.join("store/new").exists());
}
#[cfg(unix)]
async fn shell(
    manager: &Commands,
    temp: &Temp,
    command: &str,
    timeout: Value,
    cancel: &AtomicBool,
) -> Value {
    manager
        .execute(
            commands::shell_name(),
            &json!({"command":command,"timeout":timeout}),
            &temp.0,
            &temp.0.join("store"),
            true,
            cancel,
        )
        .await
        .unwrap()
}
#[cfg(unix)]
#[tokio::test]
async fn real_shell_is_noninteractive_utf8_bounded_and_scripts_are_unique_and_removed() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = AtomicBool::new(false);
    let result=shell(&manager,&temp,"printf '\\360\\237'; sleep .03; printf '\\230\\200'; printf '\\033[3'; sleep .03; printf '1mred\\033[0m'; printf err >&2",json!(2),&cancel).await;
    assert_eq!(result["code"], 0);
    let text = result["output"].as_str().unwrap();
    // Streams are independently decoded; stderr may arrive between stdout reads.
    for marker in ["😀", "red", "err"] {
        assert_eq!(text.matches(marker).count(), 1, "{result}");
    }
    assert!(
        text.find("😀").unwrap() < text.find("red").unwrap(),
        "{result}"
    );
    assert!(!text.contains('\u{fffd}'));
    assert!(!text.contains('\u{1b}'));
    let result = shell(
        &manager,
        &temp,
        "read answer; printf 'read=%s' \"$?\"",
        json!(2),
        &cancel,
    )
    .await;
    assert_eq!(result["output"], "read=1");
    let first = shell(&manager, &temp, "printf %s \"$0\"", json!(2), &cancel).await;
    let second = shell(&manager, &temp, "printf %s \"$0\"", json!(2), &cancel).await;
    assert_ne!(first["output"], second["output"]);
    for result in [first, second] {
        assert!(!std::path::Path::new(result["output"].as_str().unwrap()).exists());
    }
    let large = shell(&manager, &temp, "printf '%032000d' 0", json!(2), &cancel).await;
    let text = large["output"].as_str().unwrap();
    assert!(text.contains("2000 characters omitted"));
    assert!(text.len() < 30100);
}
#[cfg(target_os = "linux")]
fn running(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
        s.rsplit_once(") ")
            .is_some_and(|(_, s)| !s.starts_with('Z'))
    })
}
#[cfg(target_os = "linux")]
async fn owned_pid(path: &std::path::Path) -> i32 {
    let start = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse()
        {
            return pid;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "owned fixture did not write pid"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
#[cfg(target_os = "linux")]
async fn dead(pid: i32) {
    let start = Instant::now();
    while running(pid) {
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "owned child still running: {pid}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn shell_owns_a_detached_session_and_cancellation_reaps_it() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = AtomicBool::new(false);
    let future = shell(
        &manager,
        &temp,
        "printf %s $$ > leader.pid; sleep 30",
        json!(10),
        &cancel,
    );
    let observe = async {
        let pid = owned_pid(&temp.0.join("leader.pid")).await;
        let session = nix::unistd::getsid(Some(nix::unistd::Pid::from_raw(pid))).unwrap();
        // Cancel before asserting so even a failed session assertion cleans up.
        cancel.store(true, Ordering::Release);
        (pid, session.as_raw())
    };
    let (result, (pid, session)) = tokio::join!(future, observe);
    assert_eq!(result["cancelled"], true);
    dead(pid).await;
    assert_eq!(
        session, pid,
        "shell must own a fresh session without a terminal"
    );
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn cancellation_timeout_and_shutdown_stop_only_active_owned_trees() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = Arc::new(AtomicBool::new(false));
    let future = shell(
        &manager,
        &temp,
        "sleep 30 & printf %s $! > child.pid; wait",
        json!(10),
        &cancel,
    );
    let observe = async {
        let pid = owned_pid(&temp.0.join("child.pid")).await;
        cancel.store(true, Ordering::Release);
        pid
    };
    let (result, pid) = tokio::join!(future, observe);
    assert_eq!(result["cancelled"], true);
    dead(pid).await;
    cancel.store(false, Ordering::Release);
    let result = shell(
        &manager,
        &temp,
        "sleep 30 & printf %s $! > timeout.pid; wait",
        json!(1),
        &cancel,
    )
    .await;
    assert_eq!(result["timedOut"], true);
    dead(owned_pid(&temp.0.join("timeout.pid")).await).await;
    let future = shell(
        &manager,
        &temp,
        "sleep 30 & printf %s $! > shutdown.pid; wait",
        json!(10),
        &cancel,
    );
    let stop = async {
        let pid = owned_pid(&temp.0.join("shutdown.pid")).await;
        manager.shutdown().await;
        pid
    };
    let (result, pid) = tokio::join!(future, stop);
    assert_eq!(result["cancelled"], true);
    dead(pid).await;
    assert!(
        manager
            .execute(
                commands::shell_name(),
                &json!({"command":"echo no"}),
                &temp.0,
                &temp.0.join("store"),
                true,
                &cancel
            )
            .await
            .is_err()
    );
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn completed_background_jobs_survive_exit_grace_and_app_shutdown() {
    for redirect in [true, false] {
        let temp = Temp::new();
        let manager = temp.manager();
        let cancel = AtomicBool::new(false);
        let command = if redirect {
            "sleep 30 >/dev/null 2>&1 & printf %s $! > background.pid; printf done"
        } else {
            "sleep 30 & printf %s $! > background.pid; printf done"
        };
        let start = Instant::now();
        let result = shell(&manager, &temp, command, json!(2), &cancel).await;
        let elapsed = start.elapsed();
        let pid = owned_pid(&temp.0.join("background.pid")).await;
        assert_eq!(result["code"], 0);
        assert_eq!(result["output"], "done");
        assert!(elapsed < Duration::from_secs(2));
        if !redirect {
            assert!(elapsed >= Duration::from_millis(800));
        }
        manager.shutdown().await;
        assert!(running(pid), "completed background server was killed");
        nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid),
            nix::sys::signal::Signal::SIGKILL,
        )
        .unwrap();
        dead(pid).await;
    }
}
#[cfg(unix)]
#[tokio::test]
async fn git_uses_process_local_identity_and_flags_without_touching_git_config() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = AtomicBool::new(false);
    // Keep the request value alive across each async call.
    async fn run(manager: &Commands, temp: &Temp, args: Value, cancel: &AtomicBool) -> Value {
        manager
            .execute(
                "git",
                &json!({"args":args}),
                &temp.0,
                &temp.0.join("store"),
                true,
                cancel,
            )
            .await
            .unwrap()
    }
    assert_eq!(
        run(&manager, &temp, json!(["init"]), &cancel).await["code"],
        0
    );
    std::fs::write(temp.0.join("plain.txt"), "fixture").unwrap();
    assert_eq!(
        run(&manager, &temp, json!(["add", "plain.txt"]), &cancel).await["code"],
        0
    );
    let before = std::fs::read(temp.0.join(".git/config")).unwrap();
    let result = run(
        &manager,
        &temp,
        json!(["commit", "-m", "literal $(touch NEVER) ; & message"]),
        &cancel,
    )
    .await;
    assert_eq!(result["code"], 0, "{result}");
    assert_eq!(std::fs::read(temp.0.join(".git/config")).unwrap(), before);
    assert!(!temp.0.join("NEVER").exists());
    let log = run(
        &manager,
        &temp,
        json!(["log", "-1", "--format=%an|%ae|%s"]),
        &cancel,
    )
    .await;
    assert_eq!(
        log["output"],
        "Scoria|scoria@localhost|literal $(touch NEVER) ; & message"
    );
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn dropping_a_pending_command_future_cleans_its_owned_tree_and_registry() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = AtomicBool::new(false);
    let result = tokio::time::timeout(
        Duration::from_millis(300),
        shell(
            &manager,
            &temp,
            "sleep 30 & printf %s $! > dropped.pid; wait",
            json!(10),
            &cancel,
        ),
    )
    .await;
    assert!(result.is_err());
    let pid = owned_pid(&temp.0.join("dropped.pid")).await;
    dead(pid).await;
    tokio::time::timeout(Duration::from_secs(2), manager.shutdown())
        .await
        .unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn cancellation_during_exit_grace_never_reuses_a_completed_process_authority() {
    let temp = Temp::new();
    let manager = temp.manager();
    let cancel = AtomicBool::new(false);
    let run = shell(
        &manager,
        &temp,
        "sleep 30 & printf %s $! > grace.pid; printf done",
        json!(2),
        &cancel,
    );
    let stop = async {
        let pid = owned_pid(&temp.0.join("grace.pid")).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        cancel.store(true, Ordering::Release);
        manager.shutdown().await;
        pid
    };
    let (result, pid) = tokio::join!(run, stop);
    assert_eq!(result["cancelled"], true);
    assert_eq!(result["code"], 0);
    assert!(running(pid));
    nix::sys::signal::kill(
        nix::unistd::Pid::from_raw(pid),
        nix::sys::signal::Signal::SIGKILL,
    )
    .unwrap();
    dead(pid).await;
}
