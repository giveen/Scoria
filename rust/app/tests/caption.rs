#[path = "../src/caption.rs"]
mod caption;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn original_titlebar_theme_and_height_match() {
    // Private peer/Quick content must never acquire a second caption owner.
    assert!(!caption::visible(true, true, false, false));
    assert!(!caption::visible(true, false, true, false));
    let mut cases = Vec::new();
    for choice in ["dark", "light", "basalt", "system", "unknown"] {
        for system_dark in [false, true] {
            for zoom in [0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3.] {
                cases.push(json!({"choice":choice,"systemDark":system_dark,"zoom":zoom}));
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg("tests/support/caption.cjs")
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&serde_json::to_vec(&cases).unwrap())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(expected.len(), 100);
    for (case, expected) in cases.iter().zip(expected) {
        let colors = caption::colors(
            case["choice"].as_str().unwrap(),
            case["systemDark"].as_bool().unwrap(),
        );
        assert_eq!(
            json!({"colors":{"background":colors.background,"symbols":colors.symbols,"foreground":colors.foreground},"height":caption::overlay_height(case["zoom"].as_f64().unwrap()as f32)as u32}),
            expected,
            "{case}"
        );
    }
}
