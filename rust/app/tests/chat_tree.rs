use chat_tree::{Node, Row, tree};
use scoria::chat_tree;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};
fn original(cases: &Value) -> Value {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-chat-tree.cjs"))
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
        .write_all(cases.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn native(chats: &Value) -> Value {
    let nodes: Vec<_> = chats
        .as_array()
        .unwrap()
        .iter()
        .map(|chat| Node {
            id: chat["id"].as_str().unwrap(),
            parent: chat["fork"].as_str(),
            updated: chat["updated"].as_i64().unwrap(),
        })
        .collect();
    json!(
        tree(&nodes)
            .into_iter()
            .map(|row| json!({"index":row.index,"depth":row.depth}))
            .collect::<Vec<_>>()
    )
}
#[test]
fn actual_source_family_sorting_clamped_depth_orphans_cycles_and_stable_ties() {
    let cases = json!([
        [],
        [{"id":"old","updated":1},{"id":"new","updated":5},{"id":"tie","updated":5}],
        [{"id":"parent","updated":1},{"id":"other","updated":8},{"id":"child","fork":"parent","updated":10}],
        [{"id":"parent","updated":1},{"id":"a","fork":"parent","updated":2},{"id":"b","fork":"parent","updated":99},{"id":"deep","fork":"a","updated":100},{"id":"deeper","fork":"deep","updated":5}],
        [{"id":"orphan","fork":"outside-group","updated":7},{"id":"root","updated":2}],
        [{"id":"self","fork":"self","updated":3},{"id":"child","fork":"self","updated":4}],
        [{"id":"a","fork":"b","updated":1},{"id":"b","fork":"c","updated":2},{"id":"c","fork":"a","updated":3}],
        [{"id":"a","fork":"b","updated":1},{"id":"b","fork":"c","updated":3},{"id":"c","fork":"a","updated":2},{"id":"kid","fork":"a","updated":10}],
        [{"id":"constructor","updated":1},{"id":"__proto__","fork":"constructor","updated":7}]
    ]);
    let reference = original(&cases);
    for (at, chats) in cases.as_array().unwrap().iter().enumerate() {
        assert_eq!(native(chats), reference[at], "case {at}: {chats}");
    }
}
#[test]
fn valid_forests_match_actual_source_across_deterministic_shuffles() {
    let mut cases = Vec::new();
    let mut seed = 0x5c0f1a_u64;
    for count in 1..=64 {
        let mut chats = Vec::new();
        for index in 0..count {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let parent = if index == 0 || seed.is_multiple_of(4) {
                None
            } else {
                Some(format!("chat-{}", seed as usize % index))
            };
            chats
                .push(json!({"id":format!("chat-{index}"),"fork":parent,"updated":(seed>>32)%100}));
        }
        for index in (1..count).rev() {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            chats.swap(index, seed as usize % (index + 1));
        }
        cases.push(Value::Array(chats));
    }
    let reference = original(&json!(cases));
    for (at, chats) in cases.iter().enumerate() {
        assert_eq!(native(chats), reference[at], "forest {at}");
    }
}
#[test]
fn deep_imported_fork_chains_use_bounded_native_stack_and_keep_every_chat() {
    let ids: Vec<_> = (0..20000).map(|index| format!("chat-{index}")).collect();
    let nodes: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(at, id)| Node {
            id,
            parent: at.checked_sub(1).map(|parent| ids[parent].as_str()),
            updated: at as i64,
        })
        .collect();
    let rows = tree(&nodes);
    assert_eq!(rows.len(), nodes.len());
    assert_eq!(rows[0], Row { index: 0, depth: 0 });
    assert!(rows[2..].iter().all(|row| row.depth == 2));
    assert_eq!(rows.last().unwrap().index, 19999);
}

#[test]
fn source_group_boundaries_keep_pinned_routine_home_and_project_families_separate() {
    let base = json!({"id":"a","pinned":false,"routine":false,"folder":"/Work","space":null});
    let mut cases = Vec::new();
    for platform in ["linux", "darwin", "win32"] {
        for plain in [false, true] {
            for change in [
                json!({}),
                json!({"folder":"/Other"}),
                json!({"folder":"/work"}),
                json!({"space":"private"}),
                json!({"pinned":true}),
                json!({"routine":"job"}),
            ] {
                let mut right = base.clone();
                right["id"] = json!("b");
                right
                    .as_object_mut()
                    .unwrap()
                    .extend(change.as_object().unwrap().clone());
                cases.push(json!({"platform":platform,"plain":plain,"chats":[base,right]}));
            }
        }
    }
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-chat-tree-groups.cjs"))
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
        .write_all(json!(cases).to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    for (at, case) in cases.iter().enumerate() {
        fn group(chat: &Value) -> chat_tree::Group<'_> {
            chat_tree::Group {
                pinned: chat["pinned"] == true,
                routine: chat["routine"].as_bool() == Some(true)
                    || chat["routine"]
                        .as_str()
                        .is_some_and(|value| !value.is_empty()),
                home: chat["space"].is_string(),
                folder: chat["folder"].as_str().unwrap(),
            }
        }
        let chats = case["chats"].as_array().unwrap();
        assert_eq!(
            chat_tree::same_group(
                group(&chats[0]),
                group(&chats[1]),
                case["plain"].as_bool().unwrap(),
                case["platform"] != "linux"
            ),
            expected[at].as_bool().unwrap(),
            "{case}"
        );
    }
}
