use scoria::rules::{self, Outcome};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

const EVENTS: [&str; 17] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "PostToolBatch",
    "Notification",
    "SubagentStart",
    "SubagentStop",
    "TaskCreated",
    "TaskCompleted",
    "Stop",
    "StopFailure",
    "PreCompact",
    "PostCompact",
    "PostModelSwitch",
];

fn concise(value: &Value) -> Value {
    match value {
        Value::String(s) if s.len() > 100 => {
            json!({"utf16":s.encode_utf16().count(),"start":s.chars().take(25).collect::<String>(),"end":s.chars().rev().take(80).collect::<String>().chars().rev().collect::<String>()})
        }
        Value::Array(a) => json!(a.iter().map(concise).collect::<Vec<_>>()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), concise(v))).collect()),
        _ => value.clone(),
    }
}

#[test]
fn original_rule_handler_results_verdicts_and_merge_precedence_match() {
    let mut results = vec![
        Value::Null,
        json!(false),
        json!({}),
        json!({"error":"missing","code":null}),
        json!({"error":"missing"}),
        json!({"timedOut":true,"code":null}),
        json!({"code":1,"stderr":" failed "}),
        json!({"code":"0","stdout":"plain"}),
    ];
    for code in [0, 2] {
        for stdout in [
            json!(null),json!(""),json!(" plain context "),json!("\u{feff} plain context \u{feff}"),json!("[]"),json!("{broken}"),json!("{}{}"),json!("unstructured {text"),json!({"continue":false,"stopReason":"done","systemMessage":"shown"}).to_string().into(),
            json!({"decision":"approve","reason":"old allow"}).to_string().into(),
            json!({"decision":"block","reason":"old deny","additionalContext":"top note"}).to_string().into(),
            json!({"hookSpecificOutput":{"permissionDecision":"ask","permissionDecisionReason":"ask why","updatedInput":{"path":"new"},"additionalContext":"own note"}}).to_string().into(),
            json!({"hookSpecificOutput":{"permissionDecision":"deny","updatedInput":{"path":"forbidden"}}}).to_string().into(),
            json!({"hookSpecificOutput":{"permissionDecision":"allow","updatedInput":[],"updatedToolOutput":false}}).to_string().into(),
            json!({"hookSpecificOutput":{"decision":{"behavior":"allow","updatedInput":{"path":"new"}},"updatedToolOutput":0}}).to_string().into(),
            json!({"hookSpecificOutput":{"decision":{"behavior":"deny","message":"no","interrupt":true},"updatedToolOutput":{"done":true}}}).to_string().into(),
            json!("α".repeat(10002)),
        ] {results.push(json!({"code":code,"stdout":stdout}));}
    }
    let mut cases = vec![];
    for event in EVENTS {
        for handler in [
            json!({}),
            json!({"onFailure":"block"}),
            json!({"continueOnBlock":true}),
        ] {
            for result in &results {
                cases.push(json!({"op":"answer","event":event,"handler":handler,"result":result}));
            }
            for text in [
                json!(""),
                json!("bad"),
                json!("} before {"),
                json!("{\"ok\":true}"),
                json!("prefix {\"ok\":false,\"reason\":\"fix it\"} suffix"),
                json!("{\"ok\":false,\"impossible\":true}"),
                json!("{\"ok\":false,\"impossible\":\"false\"}"),
                json!("{\"ok\":0}"),
                json!("{\"ok\":false,\"reason\":{\"why\":\"no\"}}"),
                json!("{\"ok\":false,\"reason\":0}"),
            ] {
                cases.push(json!({"op":"verdict","event":event,"handler":handler,"text":text}));
            }
        }
    }
    let mut outcomes = vec![Outcome::default()];
    for decision in ["allow", "ask", "deny"] {
        outcomes.push(Outcome {
            decision: Some(decision.into()),
            reason: format!("{decision} reason"),
            input: json!({"x":decision}),
            context: vec!["".into(), decision.into()],
            instructions: decision.into(),
            ..Default::default()
        });
    }
    outcomes.push(Outcome {
        block: true,
        block_reason: "first block".into(),
        stop: true,
        stop_reason: "first stop".into(),
        output: json!(false),
        shown: vec!["shown".into()],
        failed: vec![json!("failure")],
        ..Default::default()
    });
    outcomes.push(Outcome {
        block: true,
        block_reason: "second block".into(),
        stop: true,
        stop_reason: "second stop".into(),
        output: json!(0),
        input: json!([]),
        ..Default::default()
    });
    for a in &outcomes {
        for b in &outcomes {
            for c in &outcomes {
                cases.push(json!({"op":"merge","results":[a,b,c]}));
            }
        }
    }
    assert_eq!(cases.len(), 2868);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules_outcome.cjs"))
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
    assert_eq!(expected["events"], json!(EVENTS));
    let expected = expected["results"].as_array().unwrap();
    assert_eq!(expected.len(), cases.len());
    for (case, expected) in cases.iter().zip(expected) {
        let actual = match case["op"].as_str().unwrap() {
            "answer" => rules::read_answer(
                case["event"].as_str().unwrap(),
                &case["result"],
                &case["handler"],
            ),
            "verdict" => rules::read_verdict(
                case["event"].as_str().unwrap(),
                &case["text"],
                &case["handler"],
            ),
            "merge" => rules::merge(
                &serde_json::from_value::<Vec<Outcome>>(case["results"].clone()).unwrap(),
            ),
            _ => unreachable!(),
        };
        let actual = serde_json::to_value(actual).unwrap();
        assert!(
            actual == *expected,
            "case={}\nactual={}\nexpected={}",
            concise(case),
            concise(&actual),
            concise(expected)
        );
    }
}
