use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
#[test]
fn source_plan_transitions_preserve_state_and_exact_replies() {
    let plan = json!({"id":"kept","made":1,"extra":{"keep":true},"wait":"Prior wait","steps":[{"text":"First","state":"done","proof":"Verified prior","extra":1},{"text":"Second","state":"open","extra":2}]});
    let mut cases = vec![];
    for current in [Value::Null, plan] {
        for action in ["start", "done", "drop", "add", "wait", "unknown"] {
            for step in [json!(2), json!("2"), json!(0), json!(9), Value::Null] {
                for work in [0, 1] {
                    cases.push(json!({"plan":current,"args":{"action":action,"step":step,"steps":["One","Two"],"proof":"Read the owned file and saw expected text","reason":"Changed request"},"context":{"work":work}}));
                }
            }
        }
    }
    let valid = json!({"steps":[{"text":"First","state":"open","extra":"preserve"},{"text":"Second","state":"open"}],"unknown":{"keep":true}});
    for steps in [
        json!([]),
        json!(["only"]),
        json!(vec!["a"; 11]),
        json!(["x".repeat(91), "b"]),
        json!("\n one \r\n two \n"),
        json!([null,1,true,{"x":1},["a","b"]]),
    ] {
        for action in ["start", "add"] {
            cases.push(json!({"plan":valid,"args":{"action":action,"steps":steps},"context":{}}));
        }
    }
    for check in [
        json!({"command":"test","code":0.0}),
        json!({"command":"test","code":null}),
        json!({"command":"test","code":1}),
        json!({"command":"test","code":"0"}),
    ] {
        for answered in [true, false] {
            cases.push(json!({"plan":valid,"args":{"action":"done","step":1,"proof":"Read back the expected text"},"context":{"answered":answered,"check":check}}));
        }
    }
    for proof in [
        "done",
        "Everything is done!",
        "short",
        "Read the expected text",
        &"x".repeat(420),
    ] {
        cases.push(json!({"plan":valid,"args":{"action":"done","step":1,"proof":proof},"context":{"work":1}}));
    }
    for after in [
        json!(null),
        json!(0),
        json!("1"),
        json!(-1),
        json!(2),
        json!(2.5),
        json!(false),
    ] {
        cases.push(json!({"plan":valid,"args":{"action":"add","after":after,"steps":["Inserted"]},"context":{}}));
    }
    for plan in [json!(1), json!("bad"), json!({"steps":null})] {
        cases.push(
            json!({"plan":plan,"args":{"action":"wait","reason":"Need answer"},"context":{}}),
        );
    }
    cases.push(json!({"plan":valid,"args":{"action":"done","step":1,"proof":"Read the expected text"},"context":{"work":1,"check":{}}}));
    cases
        .push(json!({"plan":valid,"args":{"action":["wait"],"reason":"Need answer"},"context":{}}));
    cases.push(json!({"plan":{"steps":[{"text":"Same","state":"open"},{"text":"Same","state":"open"}]},"args":{"action":"start","steps":["New","Next"]},"context":{}}));
    for plan in [
        valid.clone(),
        json!({"steps":[]}),
        json!({"steps":[{"text":"A","state":"done","proof":"Read"},{"text":"B","state":"dropped","reason":"New request"}]}),
    ] {
        cases.push(json!({"op":"inspect","plan":plan}));
    }
    for text in [
        "small".into(),
        "x".repeat(240),
        "x".repeat(239),
        "```widget\n{}\n```".into(),
        "```text\nlong code\n```".into(),
        "![picture](ogpic://chat/x/a.webp)".into(),
        "head\nThe plan now:\nold\nThe plan now:\nlatest".into(),
    ] {
        cases.push(json!({"op":"text","text":text}));
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/plan.cjs"))
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
        .unwrap();
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let expected: Vec<Value> = serde_json::from_slice(&result.stdout).unwrap();
    for (test, expected) in cases.iter().zip(expected) {
        let actual = match test["op"].as_str() {
            Some("inspect") => {
                json!({"open":scoria::plan::open(&test["plan"]),"finished":scoria::plan::finished(&test["plan"]),"current":scoria::plan::current(&test["plan"]),"tally":scoria::plan::tally(&test["plan"]),"lines":scoria::plan::lines(&test["plan"])})
            }
            Some("text") => {
                json!({"answer":scoria::plan::answer(&test["text"]),"seen":scoria::plan::seen(&test["text"])})
            }
            _ => scoria::plan::apply(&test["plan"], &test["args"], &test["context"], 12345)
                .unwrap_or(json!({"threw":true})),
        };
        assert_eq!(actual, expected, "{test}");
    }
    assert_eq!(cases.len(), 168);
}
