use scoria::rules::{Matcher, editor};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};
#[test]
fn source_editor_spec_and_block_mutations_match() {
    let spec = editor::editor_spec();
    let mut cases = vec![];
    for event in scoria::rules::schema()["events"]
        .as_object()
        .unwrap()
        .keys()
    {
        let base = json!({"id":"owned","name":"rule","event":event,"matcher":"Read","if":[{"field":"path","op":"inFolder","value":"C:/private"},{"field":"command","op":"contains","value":"git"},{"field":"prompt","op":"contains","value":"hello"},{"field":"message","op":"contains","value":"waiting"}],"then":[{"type":"deny"},{"type":"ask"},{"type":"allow"},{"type":"context","text":"x"},{"type":"check","command":"test"},{"type":"keepGoing"},{"type":"stop"},{"type":"notify"},{"type":"log"},{"type":"command","command":"script"},{"type":"http","url":"https://example.test"},{"type":"prompt","prompt":"judge"}],"opaque":{"keep":true}});
        for when in spec["when"].as_array().unwrap() {
            cases.push(json!({"op":"when","rule":base,"value":when["key"]}));
        }
        cases.push(json!({"op":"fields","rule":base}));
        for action in scoria::rules::schema()["can"][event]
            .as_array()
            .unwrap()
            .iter()
            .chain(spec["handlers"].as_array().unwrap())
        {
            for platform in ["win32", "darwin", "linux"] {
                cases.push(json!({"op":"add","rule":base,"value":format!("then:{}",action.as_str().unwrap()),"platform":platform}));
            }
        }
        for field in editor::fields(&base) {
            cases.push(
                json!({"op":"add","rule":base,"value":format!("if:{field}"),"platform":"linux"}),
            );
        }
    }
    for matcher in ["", "Read", "MyCustomTool", "mcp__browser__.*"] {
        let base = json!({"event":"PreToolUse","matcher":matcher,"if":[],"then":[{"type":"ask"}]});
        for step in spec["steps"].as_array().unwrap() {
            cases.push(json!({"op":"steps","rule":base,"value":step["key"]}));
        }
        cases.push(json!({"op":"steps","rule":base,"value":"custom"}));
    }
    for from in editor::fields(&json!({"event":"PreToolUse"})) {
        let base = json!({"event":"PreToolUse","if":[{"field":from,"op":if from=="risky"{"isOn"}else{"regex"},"value":"saved"}],"then":[{"type":"ask"}]});
        for field in editor::fields(&base) {
            cases.push(json!({"op":"field","rule":base,"value":field}));
        }
        for op in spec["ops"].as_array().unwrap() {
            cases.push(json!({"op":"op","rule":base,"value":op}));
        }
        if from == "path" {
            cases.push(json!({"op":"op","rule":base,"value":"inFolder"}));
        }
    }
    for on in [true, false] {
        for kind in [
            "allow",
            "deny",
            "stop",
            "ask",
            "check",
            "keepGoing",
            "command",
            "http",
            "prompt",
            "notify",
            "context",
            "log",
            "unknown",
        ] {
            for event in ["PreToolUse", "Stop", "Notification"] {
                cases.push(json!({"op":"kind","rule":{"event":event,"on":on,"then":[{"type":kind,"command":"test","url":"https://example.test","prompt":"judge"}]}}));
            }
        }
    }
    for shell in ["powershell", "bash"] {
        cases.push(json!({"op":"shell","rule":{"event":"PreToolUse","then":[{"type":"command","command":"test"}]},"value":shell}));
    }
    for part in [
        "name", "ccIf", "matcher", "value", "reason", "text", "command", "url", "prompt", "mcpTool",
    ] {
        for value in ["", "owned", "line\n😀"] {
            cases.push(json!({"op":"text","part":part,"value":value,"rule":{"event":"PreToolUse","name":"before","matcher":"Bash","ccIf":"before","if":[{"field":"path","op":"contains","value":"before"}],"then":[{"type":"mcp_tool","server":"server","tool":"tool","unknown":"retained"}]}}));
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules-editor.cjs"))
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
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(editor::editor_spec(), &expected["spec"]);
    let values = expected["values"].as_array().unwrap();
    assert_eq!(values.len(), cases.len());
    for (test, expected) in cases.iter().zip(values) {
        let mut rule = test["rule"].clone();
        let value = test["value"].as_str().unwrap_or_default();
        let cancel = AtomicBool::new(false);
        let result = match test["op"].as_str().unwrap() {
            "fields" => json!(editor::fields(&rule)),
            "text" => {
                editor::update_text(&mut rule, test["part"].as_str().unwrap(), 0, value).unwrap();
                rule
            }
            "kind" => json!(editor::kind(&rule, &mut Matcher::new(&cancel)).unwrap()),
            "when" => {
                editor::choose_when(&mut rule, value).unwrap();
                rule
            }
            "steps" => {
                editor::choose_step(&mut rule, value).unwrap();
                rule
            }
            "field" => {
                editor::choose_field(&mut rule, 0, value).unwrap();
                rule
            }
            "op" => {
                editor::choose_operator(&mut rule, 0, value).unwrap();
                rule
            }
            "shell" => {
                editor::choose_shell(&mut rule, 0, value).unwrap();
                rule
            }
            "add" => {
                let (part, key) = value.split_once(':').unwrap();
                editor::add_block(&mut rule, part, key, test["platform"].as_str().unwrap())
                    .unwrap();
                rule
            }
            _ => panic!("Unknown editor case"),
        };
        assert_eq!(&result, expected, "{test}");
    }
    eprintln!("{} actual Source editor cases", cases.len());
    assert_eq!(cases.len(), 1004);
}
