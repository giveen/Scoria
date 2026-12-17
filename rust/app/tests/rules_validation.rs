use scoria::rules::{self, Matcher};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    io::Write,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

fn normalize(mut value: Value, op: &str) -> Value {
    fn rule(value: &mut Value) {
        if let Some(object) = value.as_object_mut() {
            let id = object.get("id").and_then(Value::as_str).unwrap();
            assert!(id.starts_with('r') && id.len() > 10);
            object.insert("id".into(), json!("<generated>"));
        }
    }
    if op == "import" {
        let values = value.as_array_mut().unwrap();
        let ids: BTreeSet<_> = values.iter().filter_map(|v| v["id"].as_str()).collect();
        assert_eq!(ids.len(), values.len());
        for value in values {
            rule(value)
        }
    }
    if op == "pasted" && !value.is_null() {
        for value in value["rules"].as_array_mut().unwrap() {
            rule(value)
        }
    }
    if op == "shaped" && value.get("rule").is_some() {
        rule(&mut value["rule"])
    }
    value
}

// JavaScript has one binary64 Number type; JSON 2 and 2.0 are the same value.
// Compare exact binary64 values, without introducing a float tolerance.
fn numbers(value: Value) -> Value {
    match value {
        Value::Number(n) => json!(n.as_f64().unwrap()),
        Value::Array(a) => json!(a.into_iter().map(numbers).collect::<Vec<_>>()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, v)| (k, numbers(v))).collect()),
        _ => value,
    }
}

#[test]
fn original_schema_issues_import_paste_shape_and_json_extraction_match() {
    let mut cases = vec![];
    let mut events: Vec<Value> = rules::schema()["events"]
        .as_object()
        .unwrap()
        .keys()
        .map(|key| json!(key))
        .collect();
    events.extend(
        rules::schema()["foreign"]
            .as_array()
            .unwrap()
            .iter()
            .cloned(),
    );
    events.extend([json!("Unknown"), json!("")]);
    let actions = vec![
        json!({"type":"allow"}),
        json!({"type":"deny"}),
        json!({"type":"ask"}),
        json!({"type":"context","text":"note"}),
        json!({"type":"check","command":""}),
        json!({"type":"check","command":"owned check"}),
        json!({"type":"keepGoing"}),
        json!({"type":"notify"}),
        json!({"type":"log"}),
        json!({"type":"stop"}),
        json!({"type":"command","command":"owned script"}),
        json!({"type":"command"}),
        json!({"type":"command","command":false}),
        json!({"type":"http","url":"HTTPS://owned.invalid/hook"}),
        json!({"type":"http","url":"file:///private"}),
        json!({"type":"prompt","prompt":"\u{feff} "}),
        json!({"type":"prompt","prompt":"Judge $ARGUMENTS"}),
        json!({"type":"mcp_tool"}),
        json!({"type":"agent"}),
        json!({"type":"unknown"}),
        json!({"type":false}),
        json!(null),
        json!([]),
    ];
    for event in &events {
        for action in &actions {
            cases.push(json!({"op":"issues","rule":{"event":event,"then":[action]}}));
        }
    }
    for rule in [
        Value::Null,
        json!(true),
        json!(0),
        json!("string"),
        json!([]),
        json!({}),
        json!({"event":"PreToolUse","then":{},"if":true}),
        json!({"event":"PreToolUse","then":[],"if":"a😀"}),
    ] {
        cases.push(json!({"op":"issues","rule":rule}));
    }
    for op in [
        json!("regex"),
        json!("matches"),
        json!("unknown"),
        json!(0),
        json!(["regex"]),
    ] {
        for value in [
            json!("["),
            json!("(?<=a)b"),
            json!(r"(.)\1"),
            json!("(?i)foo"),
            json!("*.env"),
            json!(null),
            json!({"x":1}),
            json!(2.0),
        ] {
            cases.push(json!({"op":"issues","rule":{"event":"PreToolUse","then":[{"type":"ask"}],"if":[{"field":"path","op":op,"value":value}],"matcher":"Bash|PowerShell"}}));
        }
    }
    for matcher in [
        json!("["),
        json!("**"),
        json!("mcp__browser__.*"),
        json!("(?i)foo"),
        json!("Bash|Read"),
        json!(null),
        json!(2.0),
    ] {
        cases.push(json!({"op":"issues","rule":{"event":"PreToolUse","matcher":matcher,"then":[{"type":"allow"}]}}));
    }
    let handlers = vec![
        json!({"type":"command","command":"python C:/hooks/check.one.py --flag","if":"Bash(git push*)","once":true,"statusMessage":"wait","timeout":3,"extra":{"keep":true}}),
        json!({"type":"command","command":"  echo\u{a0}  two words  "}),
        json!({"type":"command","command":"node é.js_suffix"}),
        json!({"type":"command","command":"Check.PS1"}),
        json!({"type":"http","url":"https://owned.invalid/path"}),
        json!({"type":"http","url":"HTTPS://owned.invalid/path"}),
        json!({"type":"prompt","prompt":"  Ask $ARGUMENTS before going  "}),
        json!({"type":"mcp_tool","server":"owned","tool":"check"}),
        json!({"type":"agent","prompt":"Judge"}),
        json!({"type":"future"}),
        json!({"type":2.0}),
        json!([]),
        json!(false),
        Value::Null,
    ];
    for event in &events {
        cases.push(json!({"op":"import","hooks":{event.as_str().unwrap():[{"matcher":"Bash|Read","hooks":handlers}]},"from":{"file":"/owned/settings.json","scope":"project"}}));
    }
    for data in [
        json!({"rules":[{"id":"old","event":"Stop","then":[{"type":"keepGoing"}]}]}),
        json!({"rules":[null,1,true,"é",[]]}),
        json!([]),
        json!([{"event":"Stop"}]),
        json!([null]),
        json!({"event":"Stop","name":"direct","from":{"keep":true}}),
        json!({"hooks":{"PreToolUse":[{"hooks":handlers}]}}),
        json!({"Setup":[{"hooks":[{"type":"command","command":"echo owned"}]}]}),
        json!({"hooks":null}),
        json!({"unknown":[]}),
        Value::Null,
        json!(false),
        json!("text"),
    ] {
        cases.push(json!({"op":"pasted","text":data.to_string()}));
    }
    cases.push(json!({"op":"pasted","text":"{broken}"}));
    for raw in [
        Value::Null,
        json!(false),
        json!(true),
        json!({}),
        json!({"event":"Stop","name":"x".repeat(70),"if":[false,{},[],{"field":"command","op":"matches","value":"(?i)^git "}],"then":[false,null,[],{"type":"keepGoing"}]}),
        json!({"event":"PreToolUse","name":["alias"],"matcher":["Bash"],"if":[{"field":"path","op":"matches","value":"(?i)plain"},{"field":"path","op":"regex","value":"(?IM)^secret$"}],"then":[{"type":"ask"}]}),
        json!({"event":"Stop","then":[{"type":"check","command":"test owned"}]}),
    ] {
        cases.push(json!({"op":"shaped","raw":raw}));
    }
    for text in [
        "prefix {\"name\":\"one\"} suffix",
        "{}{}",
        "} before {",
        "[] {}",
        "{broken}",
        "[]",
        "",
        "{\"emoji\":\"😀\"}",
    ] {
        cases.push(json!({"op":"parse","text":text}));
    }
    assert_eq!(cases.len(), 924);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules_validation.cjs"))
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
    assert_eq!(rules::schema(), &expected["schema"]);
    let expected = expected["results"].as_array().unwrap();
    assert_eq!(cases.len(), expected.len());
    let cancel = AtomicBool::new(false);
    for (case, expected) in cases.iter().zip(expected) {
        let mut matcher = Matcher::new(&cancel);
        let op = case["op"].as_str().unwrap();
        let value = match op {
            "issues" => rules::issues(&case["rule"], &mut matcher).map(|v| json!(v)),
            "import" => Ok(json!(rules::import_claude(&case["hooks"], &case["from"]))),
            "pasted" => Ok(rules::read_pasted(&case["text"]).unwrap_or(Value::Null)),
            "parse" => Ok(rules::parse_rule(&case["text"]).unwrap_or(Value::Null)),
            "shaped" => rules::shaped(&case["raw"], &mut matcher),
            _ => unreachable!(),
        }
        .unwrap_or_else(|error| {
            assert_eq!(error.to_string(), "Rule conditions must be iterable");
            json!({"errorClass":"TypeError"})
        });
        let actual = numbers(normalize(value, op));
        let expected = numbers(expected.clone());
        if actual != expected {
            if let Some((index, (actual, expected))) = actual
                .as_array()
                .zip(expected.as_array())
                .and_then(|(a, b)| a.iter().zip(b).enumerate().find(|(_, (a, b))| a != b))
            {
                panic!("op={op}, item={index}, actual={actual}, expected={expected}");
            }
            panic!("op={op}, actual={actual}, expected={expected}");
        }
    }
}

#[test]
fn schema_rejects_inherited_object_properties_as_rule_operators_and_events() {
    let cancel = AtomicBool::new(false);
    let mut matcher = Matcher::new(&cancel);
    let issues=rules::issues(&json!({"event":"constructor","then":[{"type":"allow"}],"if":[{"field":"path","op":"constructor","value":"ignored"}]}),&mut matcher).unwrap();
    assert!(issues.iter().any(|v| v["code"] == "unknownEvent"));
    assert!(issues.iter().any(|v| v["code"] == "unknownOp"));
    assert!(rules::read_pasted(&json!("{\"constructor\":[]}")).is_none());
}
