use scoria::awake::windows::{restoration_commands, script};
#[cfg(unix)]
use scoria::awake::{InhibitorBackend, windows::Windows};
use serde_json::{Value, json};
#[cfg(unix)]
use std::time::{Duration, Instant};
use std::{fs, path::PathBuf, process::Command};

struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-power-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn windows_watchdog_and_recovery_argv_match_actual_original_javascript() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = Temporary::new();
    let scheme = "12345678-abcd-ABCD-0123-123456789abc";
    let values = vec![
        json!({"sub":"SUB_BUTTONS","setting":"LIDACTION","ac":1,"dc":2}),
        json!({"sub":"SUB_SLEEP","setting":"STANDBYIDLE","ac":900,"dc":0}),
    ];
    let mut cases = Vec::new();
    for lid in [false, true] {
        for profile in [
            r"C:\Users\Scoria\profile",
            r"C:\Users\A'b @@FLAG@@ 🦀\profile",
        ] {
            cases.push(json!({"pid":4711,"profile":profile,"flag":format!("{profile}\\awake-4711-2.flag"),"lid":lid,"restore":{"scheme":scheme,"values":values}}));
        }
    }
    for state in [
        json!({"scheme":"unsafe&command","values":values}),
        json!({"scheme":scheme,"values":{"sub":"SUB_SLEEP","setting":"STANDBYIDLE","ac":-1,"dc":4294967297u64}}),
        json!({"scheme":scheme,"values":[{"sub":"bad-injected","setting":"LIDACTION","ac":1,"dc":2},{"sub":"SUB_SLEEP","setting":"STANDBYIDLE","ac":"0x10","dc":1.9}]}),
        json!({"scheme":scheme,"values":[{"sub":"SUB_SLEEP","setting":"STANDBYIDLE","ac":[],"dc":["2"]}]}),
    ] {
        cases.push(json!({"pid":4711,"profile":r"C:\profile","flag":r"C:\profile\awake-4711-3.flag","lid":true,"restore":state}));
    }
    let input = temp.path().join("cases.json");
    fs::write(&input, serde_json::to_vec(&cases).unwrap()).unwrap();
    let result = Command::new("node")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/awake_reference.cjs"))
        .arg(&root)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&result.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        let profile = case["profile"].as_str().unwrap();
        assert_eq!(
            script(
                4711,
                case["lid"].as_bool().unwrap(),
                case["flag"].as_str().unwrap(),
                &format!("{profile}\\awake-restore.json"),
                ""
            ),
            expected["script"].as_str().unwrap()
        );
        assert_eq!(
            json!(restoration_commands(&case["restore"]).unwrap_or_default()),
            expected["commands"]
        );
    }
}

#[cfg(unix)]
#[test]
fn native_keeper_payload_owns_unique_flags_waits_for_restoration_and_cleans_failed_spawns() {
    use std::os::unix::fs::PermissionsExt;
    let temp = Temporary::new();
    let profile = temp.path().join("A'b @@STATE@@ 🦀");
    let keeper = temp.path().join("keeper.py");
    fs::write(&keeper,r##"#!/usr/bin/python3
import base64,json,os,re,sys,time
from pathlib import Path
script=base64.b64decode(os.environ['SCORIA_AWAKE_SCRIPT']).decode('utf-16le')
flag=Path(re.search(r"\$flag = '((?:[^']|'')*)'",script).group(1).replace("''", "'"))
log=Path(__file__).with_suffix('.jsonl')
with log.open('a') as output:output.write(json.dumps({'event':'start','flag':str(flag),'script':script,'args':sys.argv[1:]})+'\n')
while flag.exists():time.sleep(.02)
time.sleep(.15)
with log.open('a') as output:output.write(json.dumps({'event':'restored','flag':str(flag)})+'\n')
"##).unwrap();
    fs::set_permissions(&keeper, fs::Permissions::from_mode(0o700)).unwrap();
    let log = keeper.with_extension("jsonl");
    let read = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>()
    };
    let wait = |condition: &dyn Fn() -> bool| {
        let until = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < until, "Power fixture timed out");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let mut backend = Windows::with_keeper(profile.clone(), keeper);
    let first = backend.acquire(true).unwrap();
    wait(&|| read().len() == 1);
    assert!(first.alive().unwrap());
    let flag = PathBuf::from(read()[0]["flag"].as_str().unwrap());
    assert!(flag.is_file());
    assert_eq!(read()[0]["args"], json!(["--scoria-awake-helper"]));
    drop(first);
    assert!(!flag.exists());
    let second = backend.acquire(false).unwrap();
    wait(&|| read().len() == 3);
    let events = read();
    assert_eq!(events[1]["event"], "restored");
    assert_eq!(events[2]["event"], "start");
    assert_ne!(events[0]["flag"], events[2]["flag"]);
    assert!(
        events[2]["script"]
            .as_str()
            .unwrap()
            .contains("if ($false)")
    );
    drop(second);
    drop(backend);
    wait(&|| read().len() == 4);
    let mut missing = Windows::with_keeper(profile.clone(), temp.path().join("missing-keeper"));
    assert!(missing.acquire(true).is_err());
    assert_eq!(
        fs::read_dir(profile)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".flag"))
            .count(),
        0
    );
}
