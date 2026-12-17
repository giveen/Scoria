use scoria::rules::{Matcher, past};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

#[test]
fn original_history_preview_matches_without_running_handlers() {
    let mut cases = vec![];
    for event in [
        "UserPromptSubmit",
        "Stop",
        "PreToolUse",
        "PermissionRequest",
        "PostToolUse",
        "PostToolUseFailure",
        "Notification",
    ] {
        for prefix in [false, true] {
            for on in [false, true] {
                for result in [
                    "",
                    "Error: failed",
                    "Errors are fine",
                    "Error_thing",
                    "Exit code 0",
                    "Exit code 00",
                    "Exit code 0x",
                    "Exit code 0: ok",
                    "Exit code 1",
                    "Exit code ",
                    "Erroré",
                    "error: lowercase",
                ] {
                    let mut steps = vec![];
                    for (index, name) in [
                        "run_bash",
                        "read_file",
                        "write_file",
                        "fetch_url",
                        "web_search",
                        "browser_navigate",
                        "notepad",
                        "routine",
                        "calendar",
                        "memory",
                        "record",
                        "plan",
                        "ask_user",
                        "skill",
                        "helper",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let id = index.to_string();
                        steps.push(json!({"role":"assistant","tool_calls":[{"id":id,"function":{"name":name,"arguments":json!({"command":"git push", "path":"C:/private/file", "url":"https://example.test", "query":"needle", "content":"x"}).to_string()}}]}));
                        steps.push(
                            json!({"role":"tool","tool_call_id":id,"content":"Error: superseded"}),
                        );
                        steps.push(json!({"role":"tool","tool_call_id":id,"content":result}));
                    }
                    steps.push(json!({"tool_calls":[{"function":{"name":"read_file","arguments":"bad json"}},{"id":null,"function":{"name":"run_bash","arguments":"null"}}]}));
                    let messages = json!([{"role":"user","text":"  hello\nworld","at":3},{"role":"assistant","content":" a\n\t b\u{feff}c\u{85}d ","steps":steps,"at":4}]);
                    cases.push(json!({"prefix":prefix,"rule":{"event":event,"on":on,"then":[{"type":"command","command":"MUST NEVER RUN"}]},"chats":[{"kind":"chat","title":"skip","messages":messages},{"cwd":"C:/work","title":"first","at":8,"messages":messages},{"cwd":"/second","title":"second","at":1,"messages":[{"role":"assistant","content":"second"},{"role":"user","text":"later"}]}]}));
                }
            }
        }
    }
    for event in ["Stop", "UserPromptSubmit", "PreToolUse"] {
        for value in [
            json!(null),
            json!(false),
            json!(0),
            json!(42),
            json!(["a", "b"]),
            json!({}),
            json!("x".repeat(140)),
            json!("😀".repeat(70)),
        ] {
            cases.push(json!({"rule":{"event":event},"chats":[{"at":"10","title":false,"messages":[{"role":"assistant","content":value,"at":0},{"role":"user","text":value}]}]}));
        }
    }
    for event in [
        "PreToolUse",
        "PermissionRequest",
        "PostToolUse",
        "PostToolUseFailure",
    ] {
        for matcher in ["", "Bash", "Read|Write", "browser_.*", "mcp__browser__.*"] {
            for condition in [
                json!([]),
                json!([{"field":"command","op":"contains","value":"push"}]),
                json!([{"field":"path","op":"inFolder","value":"C:/private"}]),
                json!([{"field":"site","op":"contains","value":"example"}]),
                json!([{"field":"query","op":"regex","value":"need(le|les)"}]),
                json!([{"field":"path","op":"endsWith","value":".rs"}]),
            ] {
                cases.push(json!({"rule":{"event":event,"matcher":matcher,"if":condition},"chats":[{"at":7,"title":"filtered","cwd":"C:/work","messages":[{"role":"assistant","at":5,"steps":[{"tool_calls":[{"id":"a","function":{"name":"run_bash","arguments":"{\"command\":\"git push\"}"}},{"id":"b","function":{"name":"read_file","arguments":"{\"path\":\"C:/private/file.rs\"}"}},{"id":"c","function":{"name":"fetch_url","arguments":"{\"url\":\"https://example.test\"}"}},{"id":"d","function":{"name":"web_search","arguments":"{\"query\":\"needle\"}"}}]},{"role":"tool","tool_call_id":"a","content":"Exit code 2"}]}]}]}));
            }
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules-past.cjs"))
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
    for (test, expected) in cases.iter().zip(expected) {
        let cancel = AtomicBool::new(false);
        let mut matcher = Matcher::new(&cancel);
        let mut calls = vec![];
        let value = past(
            &mut matcher,
            &test["rule"],
            test["chats"].as_array().unwrap(),
            |cwd, p| {
                calls.push(json!([
                    cwd,
                    p.cloned().unwrap_or(json!({"undefined":true}))
                ]));
                if test["prefix"] == true {
                    Some(json!(format!(
                        "{cwd}/{}",
                        p.map(|p| match p {
                            Value::String(s) => s.clone(),
                            Value::Null => "null".into(),
                            _ => p.to_string(),
                        })
                        .unwrap_or("undefined".into())
                    )))
                } else {
                    p.cloned()
                }
            },
        )
        .unwrap();
        assert_eq!(json!({"value":value,"calls":calls}), expected, "{test}");
    }
    assert_eq!(cases.len(), 480);
}

#[test]
fn history_preview_cancellation_and_invalid_history_are_errors() {
    let cancel = AtomicBool::new(true);
    assert!(
        past(
            &mut Matcher::new(&cancel),
            &json!({"event":"Stop"}),
            &[json!({})],
            |_, p| p.cloned()
        )
        .unwrap_err()
        .to_string()
        .contains("cancelled")
    );
    let cancel = AtomicBool::new(false);
    assert!(
        past(
            &mut Matcher::new(&cancel),
            &json!({"event":"Stop"}),
            &[json!({"messages":{}})],
            |_, p| p.cloned()
        )
        .is_err()
    );
}
