use scoria::awake::macos::authorization_script;
#[cfg(unix)]
use scoria::{
    awake::{Awake, InhibitorBackend, macos::MacOS},
    store::Store,
};
use serde_json::{Value, json};
#[cfg(unix)]
use std::time::{Duration, Instant};
use std::{fs, path::PathBuf, process::Command};

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-mac-power-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn administrator_watchdog_quote_and_refusal_policy_match_actual_original_javascript() {
    let temp = Profile::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let profiles = [
        "/Users/Scoria/profile",
        r#"/Users/A'b " 🦀 $(ignored)/profile"#,
    ];
    let mut cases = Vec::new();
    for profile in profiles {
        for refused in [false, true] {
            cases.push(json!({"pid":4711,"platform":"darwin","profile":profile,"hasLid":true,"refused":refused}));
        }
    }
    cases.push(json!({"pid":4711,"platform":"darwin","profile":profiles[0],"hasLid":false}));
    let input = temp.0.join("cases.json");
    fs::write(&input, serde_json::to_vec(&cases).unwrap()).unwrap();
    let output = Command::new("node")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/awake_reference.cjs"))
        .arg(root)
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        if case["hasLid"] == true {
            let flag = format!("{}/awake-4711-1.flag", case["profile"].as_str().unwrap());
            assert_eq!(
                expected["commands"],
                json!([{"name":"osascript","args":["-e",authorization_script(4711,&flag)]}])
            );
            assert_eq!(expected["lid"], !case["refused"].as_bool().unwrap_or(false));
        } else {
            assert_eq!(expected["commands"], json!([]));
            assert_eq!(expected["lid"], true);
        }
    }
}

#[cfg(unix)]
fn fixture(temp: &Profile) -> MacOS {
    use std::os::unix::fs::PermissionsExt;
    let program = temp.0.join("program.py");
    fs::write(&program,r#"#!/usr/bin/python3
import json,os,sys,time
from pathlib import Path
root=Path(__file__).parent;role=Path(sys.argv[0]).stem
with (root/'events.jsonl').open('a') as out:out.write(json.dumps({'role':role,'pid':os.getpid(),'args':sys.argv[1:]})+'\n')
if role=='caffeinate':
 while True:time.sleep(.05)
elif role=='ioreg':
 if (root/'query-error').exists():sys.exit(1)
 if not (root/'no-lid').exists():print('AppleClamshellState = Yes')
else:
 sys.exit(1 if (root/'deny').exists() else 0)
"#).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let programs = ["caffeinate.py", "ioreg.py", "osascript.py"].map(|name| {
        let path = temp.0.join(name);
        fs::copy(&program, &path).unwrap();
        path
    });
    MacOS::with_programs(
        temp.0.join("profile"),
        programs[0].clone(),
        programs[1].clone(),
        programs[2].clone(),
    )
}
#[cfg(unix)]
fn events(temp: &Profile) -> Vec<Value> {
    fs::read_to_string(temp.0.join("events.jsonl"))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}
#[cfg(unix)]
fn wait(test: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !test() {
        assert!(Instant::now() < until, "macOS power fixture timed out");
        std::thread::sleep(Duration::from_millis(20));
    }
}
#[cfg(unix)]
fn gone(pid: i64) -> bool {
    nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), None)
        == Err(nix::errno::Errno::ESRCH)
}

#[cfg(unix)]
#[test]
fn refusal_keeps_idle_assertion_and_reselecting_lid_reauthorizes_without_a_busy_retry() {
    let temp = Profile::new();
    let backend = fixture(&temp);
    let store = Store::new(temp.0.join("profile"));
    store
        .write("awake", &json!({"on":true,"lid":true}))
        .unwrap();
    fs::write(temp.0.join("deny"), "").unwrap();
    let service = Awake::with_backend(store.clone(), Box::new(backend)).unwrap();
    assert!(service.reconcile(true).unwrap().active);
    wait(|| !service.reconcile(true).unwrap().config.lid);
    let state = service.state().unwrap();
    assert!(state.active && state.held);
    for _ in 0..5 {
        assert!(service.reconcile(true).unwrap().active);
    }
    assert_eq!(
        events(&temp)
            .iter()
            .filter(|event| event["role"] == "osascript")
            .count(),
        1
    );
    assert_eq!(
        store.read("awake").unwrap().unwrap()["lid"],
        true,
        "Authorization refusal is in-memory, as in the source"
    );
    fs::remove_file(temp.0.join("deny")).unwrap();
    service.set(None, Some(true)).unwrap();
    assert!(service.reconcile(true).unwrap().config.lid);
    wait(|| {
        events(&temp)
            .iter()
            .filter(|event| event["role"] == "osascript")
            .count()
            == 2
    });
    let pids: Vec<_> = events(&temp)
        .iter()
        .filter(|event| event["role"] == "caffeinate")
        .map(|event| event["pid"].as_i64().unwrap())
        .collect();
    assert_eq!(pids.len(), 2);
    drop(service);
    wait(|| pids.iter().all(|pid| gone(*pid)));
    assert_eq!(
        fs::read_dir(temp.0.join("profile"))
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".flag"))
            .count(),
        0
    );
}

#[cfg(unix)]
#[test]
fn desktop_or_failed_lid_query_never_authorizes_and_default_idle_request_does_not_hold_the_display()
{
    for marker in ["no-lid", "query-error"] {
        let temp = Profile::new();
        let mut backend = fixture(&temp);
        fs::write(temp.0.join(marker), "").unwrap();
        let profile = temp.0.join("profile");
        fs::create_dir_all(&profile).unwrap();
        fs::write(profile.join("awake-999-2.flag"), "old").unwrap();
        fs::write(profile.join("awake-other.flag"), "keep").unwrap();
        let lease = backend.acquire(true).unwrap();
        assert!(lease.alive().unwrap());
        wait(|| {
            events(&temp)
                .iter()
                .any(|event| event["role"] == "caffeinate")
        });
        let events = events(&temp);
        let idle = events
            .iter()
            .find(|event| event["role"] == "caffeinate")
            .unwrap();
        assert_eq!(
            idle["args"],
            json!(["-i", "-w", std::process::id().to_string()])
        );
        assert!(!events.iter().any(|event| event["role"] == "osascript"));
        assert!(!profile.join("awake-999-2.flag").exists());
        assert!(profile.join("awake-other.flag").exists());
        let pid = idle["pid"].as_i64().unwrap();
        drop(lease);
        wait(|| gone(pid));
    }
}
