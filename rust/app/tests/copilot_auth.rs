#[path = "../src/copilot/auth.rs"]
mod auth;
use serde_json::{Value, json};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

#[test]
fn auth_fingerprint_and_reuse_transitions_match_unchanged_original_acquire() {
    let mut steps = Vec::new();
    for address in [
        "/owned/copilot",
        "/owned/other",
        "/owned/./other",
        "C:\\owned\\copilot.cmd",
        "/owned/🪨",
    ] {
        for key in [
            "",
            "owned-a",
            "owned-a",
            "owned-b",
            " token with spaces ",
            "é漢字",
        ] {
            steps.push(json!({"address":address,"key":key}));
        }
        steps.push(json!({"stop":true}));
    }
    let mut child = Command::new("node")
        .arg("tests/support/copilot_auth.cjs")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{}", json!(steps)).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(actual.len(), steps.len());
    let mut previous = None;
    let (mut spawned, mut stopped) = (0, 0);
    for (step, actual) in steps.iter().zip(actual) {
        let next = if step["stop"] == true {
            None
        } else {
            Some(auth::signature(
                Path::new(step["address"].as_str().unwrap()),
                step["key"].as_str().unwrap(),
            ))
        };
        if previous != next {
            stopped += usize::from(previous.is_some());
            spawned += usize::from(next.is_some());
        }
        assert_eq!(
            actual,
            json!({"signature":next,"spawned":spawned,"stopped":stopped}),
            "{step}"
        );
        previous = next;
    }
}
