use scoria::rules::{self, Composer, CompositionOptions};
#[allow(dead_code)]
#[path = "../src/js_value.rs"]
mod js_value;
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Arc, Mutex, atomic::AtomicBool},
};

fn source(cases: &[Value]) -> Vec<Value> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules-import-order.cjs"))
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
        .write_all(serde_json::to_string(cases).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn imported(case: &Value) -> Vec<Value> {
    let mut imported = rules::import_claude(&case["hooks"], &case["from"]);
    for (index, rule) in imported.iter_mut().enumerate() {
        assert!(rule["id"].as_str().unwrap().starts_with('r'));
        rule["id"] = json!(format!("<generated-{index}>"));
    }
    imported
}
fn cases() -> Vec<Value> {
    let mut cases = vec![];
    for kind in ["command", "http", "prompt", "mcp_tool"] {
        for removed_first in [false, true] {
            for matcher in [Value::Null, json!("Bash|Read")] {
                for conditional in [json!(false), json!("Bash(git status*)")] {
                    let mut handler = serde_json::Map::new();
                    if removed_first {
                        handler.insert("if".into(), conditional.clone());
                        handler.insert("statusMessage".into(), json!("Removed status"));
                        handler.insert("once".into(), json!(true));
                    }
                    handler.insert("type".into(), json!(kind));
                    handler.insert(
                        "preservedFirst".into(),
                        json!({"nested":true,"2":"two","1":"one"}),
                    );
                    if !removed_first {
                        handler.insert("statusMessage".into(), json!("Removed status"));
                    }
                    match kind {
                        "command" => {
                            handler
                                .insert("command".into(), json!("python owned-check.py --fixture"));
                        }
                        "http" => {
                            handler.insert("url".into(), json!("https://owned.invalid/hook"));
                        }
                        "prompt" => {
                            handler.insert("prompt".into(), json!("Check the owned $ARGUMENTS"));
                        }
                        "mcp_tool" => {
                            handler.insert("server".into(), json!("Owned server"));
                            handler.insert("tool".into(), json!("owned_tool"));
                        }
                        _ => unreachable!(),
                    }
                    if !removed_first {
                        handler.insert("once".into(), json!(false));
                        handler.insert("if".into(), conditional);
                    }
                    handler.insert("timeout".into(), json!(2.0));
                    handler.insert("preservedLast".into(), json!(["last",{"b":2,"a":1}]));
                    cases.push(json!({"hooks":{"PreToolUse":[{"matcher":matcher,"hooks":[handler]}]},"from":{"scope":"project","file":"/owned/settings.json","unused":"omit"}}));
                }
            }
        }
    }
    cases
}
#[test]
fn imported_rule_and_handler_serialization_matches_original_destructuring_order() {
    let cases = cases();
    assert_eq!(cases.len(), 32);
    let expected = source(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        let actual = js_value::json_stringify(&json!(imported(case)));
        assert_eq!(
            actual,
            expected["serialized"].as_str().unwrap(),
            "case={case}"
        );
    }
}
#[tokio::test]
async fn imported_rules_feed_identical_source_adapt_and_revise_prompts() {
    let mut edits = vec![];
    // Include both omission positions and all four conditional key combinations.
    for platform in ["linux", "darwin", "win32"] {
        for mut case in cases().into_iter().take(8) {
            case["platform"] = json!(platform);
            case["edit"] = json!(true);
            case["lang"] = json!("fr");
            case["places"] = json!({"folder":"/owned/workspace"});
            case["words"] = json!("Keep the imported rule, ask politely");
            case["reply"] = json!({"name":"Repaired","event":"PreToolUse","matcher":"Bash","if":[],"then":[{"type":"ask"}]});
            edits.push(case);
        }
    }
    assert_eq!(edits.len(), 24);
    let expected = source(&edits);
    for (case, expected) in edits.iter().zip(expected) {
        let imported = imported(case);
        let cancel = AtomicBool::new(false);
        let composer = Composer::new(case["platform"].as_str().unwrap(), &cancel);
        let options = CompositionOptions {
            language: case["lang"].as_str().unwrap(),
            places: case.get("places"),
        };
        let mut actual = vec![];
        for rule in &imported {
            for op in ["adapt", "revise"] {
                let calls = Arc::new(Mutex::new(vec![]));
                let observed = calls.clone();
                let reply = json!(case["reply"].to_string());
                let callback = move |request: rules::CompletionRequest| {
                    observed.lock().unwrap().push(json!(request.messages));
                    let reply = reply.clone();
                    async move { Ok(reply) }
                };
                let result = if op == "adapt" {
                    composer.adapt(rule, options, callback).await
                } else {
                    composer
                        .revise(rule, &case["words"], options, callback)
                        .await
                };
                assert!(result.unwrap().get("error").is_none());
                actual.push(json!({"op":op,"calls":*calls.lock().unwrap()}));
            }
        }
        assert_eq!(json!(actual), expected["edits"], "case={case}");
    }
}
