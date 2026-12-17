use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn picture_radio_arrows_match_original_for_all_supported_tile_counts() {
    let mut cases = vec![];
    for count in 0..=scoria::backdrops::MAX_PICTURES {
        let ids: Vec<String> = std::iter::once(String::new())
            .chain((1..=count).map(|n| format!("picture-{n}")))
            .collect();
        for picked in ids.iter().map(String::as_str).chain(["missing"]) {
            for key in [
                "ArrowRight",
                "ArrowDown",
                "ArrowLeft",
                "ArrowUp",
                "Home",
                "End",
                " ",
            ] {
                for on_tile in [false, true] {
                    cases.push(json!({"ids":ids,"picked":picked,"key":key,"on_tile":on_tile}));
                }
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/picture_controls.cjs"))
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(expected.len(), cases.len());
    for (case, expected) in cases.iter().zip(expected) {
        let ids: Vec<_> = case["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        let next = scoria::backdrops::next_tile(
            &ids,
            case["picked"].as_str().unwrap(),
            case["key"].as_str().unwrap(),
            case["on_tile"].as_bool().unwrap(),
        );
        assert_eq!(
            json!({"next":next,"prevented":next.is_some()}),
            expected,
            "{case}"
        );
    }
    assert_eq!(
        scoria::backdrops::next_tile(&[], "", "ArrowRight", true),
        None
    );
}
