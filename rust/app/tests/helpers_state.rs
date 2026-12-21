use scoria::helpers::{
    self,
    state::{self, Helper},
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/helpers.cjs"))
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
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn source_words_short_defaults_whitespace_and_utf16_boundaries_match() {
    let values = [
        Value::Null,
        json!(false),
        json!(true),
        json!(0),
        json!(42),
        json!([]),
        json!([null, "hello", false]),
        json!({"not":"a string"}),
        json!("  a\n\tb\r\nc  "),
        json!("\u{feff}a\u{85}b\u{a0}c\u{2028}d\u{2029}"),
        json!("😀😀Task"),
        json!("A".repeat(41)),
        json!("ΟΔΟΣ Σίσυφος İ"),
    ];
    let mut cases = vec![];
    for value in values {
        cases.push(json!({"op":"words","value":value}));
        for limit in [0, 1, 2, 3, 5, 40] {
            if !value.as_str().is_some_and(|text| text.contains('😀')) || limit >= 5 {
                cases.push(json!({"op":"short","value":value,"limit":limit}));
            }
        }
    }
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        let actual = if case["op"] == "words" {
            state::words(&case["value"])
        } else {
            state::short(&case["value"], case["limit"].as_u64().unwrap() as usize)
        };
        assert_eq!(json!(actual), expected, "{case}");
    }
}
#[test]
fn actual_source_restore_report_and_storage_strip_images_preserve_message_metadata() {
    let mut cases = vec![];
    for state in ["working", "done", "stopped", "failed", "unknown"] {
        for by in ["", "user", "agent", "restart"] {
            for content in ["", "  Checked the actual file.\n\u{feff}"] {
                let helper = json!({"id":"h2","title":"Owned part","task":"Check only owned files","state":state,"stoppedBy":by,"started":1234,"ended":5555,"final":content,"files":["a.txt","b.txt","a.txt"],"error":"fixture failed","reported":true,"spent":1,"log":[{"verb":"Read","what":"a.txt","at":2000},{"verb":"Check","what":"","at":2500}],"compacted":2,"messages":[{"role":"user","content":"Task","opaque":{"keep":true}},{"role":"assistant","content":[{"type":"text","text":"Report"},{"type":"image_url","image_url":{"url":"data:image/png;base64,OWNED"},"unknown":"imageonly"}],"unknown":{"preserved":true},"tool_calls":[{"id":"call","function":{"name":"read_file","arguments":"{}"}}]}]});
                for op in ["restore", "report", "line"] {
                    cases.push(json!({"op":op,"helper":helper,"now":10000}));
                }
            }
        }
    }
    cases.push(json!({"op":"restore","helper":{},"now":10000}));
    cases.push(json!({"op":"restore","helper":{"id":"h1","state":"stopped","started":0,"ended":null,"log":null,"messages":false,"files":false,"compacted":"2","final":0,"tone":""},"now":10000}));
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        let mut helper = Helper::restore(&case["helper"], 10000).unwrap();
        let actual = match case["op"].as_str().unwrap() {
            "restore" => helper.stored(),
            "report" => {
                json!({"text":helper.report().unwrap(),"reported":helper.snapshot()["reported"]})
            }
            "line" => json!(helper.line(10000)),
            _ => unreachable!(),
        };
        assert_eq!(actual, expected, "{case}");
    }
}
#[test]
fn source_transcript_and_notes_are_exact_and_template_substitutions_do_not_recurse() {
    let messages = json!([{"role":"user","content":"Initial task, excluded"},{"role":"system","content":"Excluded system"},{"role":"user","content":[{"type":"text","text":"First"},{"type":"image_url","image_url":{"url":"data:image/png;base64,OWNED"}},{"type":"text","text":"Second"}]},{"role":"tool","content":"Actual tool result"},{"role":"assistant","content":"Actual report","tool_calls":[{"function":{"name":"read_file","arguments":"{\"path\":\"owned.txt\"}"}},{"function":{"name":"list_files"}}]},{"role":"assistant","content":null}]);
    let cases = vec![
        json!({"op":"transcript","messages":messages}),
        json!({"op":"note","name":"role","args":["Task contains __SCORIA_TITLE_63d13__ verbatim","Owned title"]}),
        json!({"op":"note","name":"reports","args":["Report contains __SCORIA_STILL_63d13__ verbatim","Still working"]}),
        json!({"op":"note","name":"fromUser","args":["Actual user message"]}),
    ];
    let expected = oracle(&cases);
    assert_eq!(
        json!(state::transcript(messages.as_array().unwrap()).unwrap()),
        expected[0]
    );
    assert_eq!(
        json!(helpers::note(
            "role",
            &[
                ("task", "Task contains __SCORIA_TITLE_63d13__ verbatim"),
                ("title", "Owned title")
            ]
        )),
        expected[1]
    );
    assert_eq!(
        json!(helpers::note(
            "reports",
            &[
                ("text", "Report contains __SCORIA_STILL_63d13__ verbatim"),
                ("still", "Still working")
            ]
        )),
        expected[2]
    );
    assert_eq!(
        json!(helpers::note(
            "fromUser",
            &[("text", "Actual user message")]
        )),
        expected[3]
    );
}
#[test]
fn source_action_sequence_resumption_inbox_reports_and_next_user_cleanup_match() {
    use scoria::helpers::state::{Conversation, Finish};
    let steps = json!([
        {"name":"spawn_agent","args":{"task_name":"  File\n check  ","message":" Check only owned files "}},
        {"name":"spawn_agent","args":{"title":"Other part","message":"Different files"}},
        {"name":"spawn_agent","args":{"task_name":"FILE CHECK","message":"Duplicate"}},
        {"name":"send_message","args":{"target":" FILE\tCHECK ","message":"Keep the unknown metadata"}},
        {"name":"tell","id":"h1","text":"  User says: leave other files alone. "},
        {"name":"list_agents","now":12100},
        {"name":"interrupt_agent","args":{"target":"file check"}},
        {"name":"finish","id":"h1","state":"stopped","final":"Observed report","now":12500},
        {"name":"news"},
        {"name":"end"},
        {"name":"send_message","args":{"target":"h1","message":"Continue from actual saved state"},"now":13000},
        {"name":"finish","id":"h2","state":"failed","error":"Actual fixture failure","now":13500},
        {"name":"finish","id":"h1","state":"done","final":"Read back the owned result.","now":14000},
        {"name":"news"},{"name":"news"},{"name":"user"},{"name":"list_agents"},
        {"name":"send_message","args":{"task_name":"missing","message":"Never run"}},
        {"name":"interrupt_agent","args":{"target":"missing"}},
        {"name":"spawn_agent","args":{"task_name":"","message":"Missing name"}},
        {"name":"spawn_agent","args":{"task_name":"Empty","message":"\u{feff}"}},
        {"name":"spawn_agent","args":{"task_name":"ΟΣ","message":"Greek title"}},
        {"name":"send_message","args":{"target":"ος","message":"Contextual lowercase"}},
        {"name":"stop"},{"name":"finish","id":"h3","state":"stopped","now":15000},{"name":"news"},{"name":"user"},{"name":"list_agents"},{"name":"end"},{"name":"user"},{"name":"list_agents"}
    ]);
    let expected = oracle(&[json!({"op":"actions","steps":steps,"now":10000})]).remove(0);
    let mut book = Conversation::default();
    let mut actual = vec![];
    let mut now = 10000;
    for step in steps.as_array().unwrap() {
        now = step["now"].as_u64().unwrap_or(now);
        let reply = match step["name"].as_str().unwrap() {
            "spawn_agent" => json!(book.spawn(&step["args"], now).unwrap().reply),
            "send_message" => json!(book.message(&step["args"], now).reply),
            "interrupt_agent" => json!(book.interrupt(&step["args"]).reply),
            "list_agents" => json!(book.list(now)),
            "news" => json!(book.news(now).unwrap()),
            "tell" => {
                json!(book.tell(step["id"].as_str().unwrap(), step["text"].as_str().unwrap()))
            }
            "user" => {
                book.new_user();
                Value::Null
            }
            "end" => {
                book.end_turn();
                Value::Null
            }
            "stop" => {
                book.stop_all("user");
                Value::Null
            }
            "finish" => {
                assert!(book.finish(
                    step["id"].as_str().unwrap(),
                    match step["state"].as_str().unwrap() {
                        "done" => Finish::Done,
                        "failed" => Finish::Failed,
                        _ => Finish::Stopped,
                    },
                    step["final"].as_str(),
                    step["error"].as_str(),
                    now
                ));
                Value::Null
            }
            _ => unreachable!(),
        };
        actual.push(json!({"reply":reply,"held":book.held,"helpers":book.helpers().iter().map(|helper|json!({"stored":helper.stored(),"inbox":helper.snapshot()["inbox"]})).collect::<Vec<_>>()}));
    }
    fn difference(left: &Value, right: &Value, path: String) -> Option<String> {
        if left == right {
            return None;
        }
        if let (Some(left), Some(right)) = (left.as_array(), right.as_array())
            && left.len() == right.len()
        {
            for (index, (left, right)) in left.iter().zip(right).enumerate() {
                if let Some(diff) = difference(left, right, format!("{path}[{index}]")) {
                    return Some(diff);
                }
            }
        }
        if let (Some(left), Some(right)) = (left.as_object(), right.as_object()) {
            let keys = left
                .keys()
                .chain(right.keys())
                .collect::<std::collections::BTreeSet<_>>();
            for key in keys {
                if let Some(diff) = difference(
                    left.get(key).unwrap_or(&Value::Null),
                    right.get(key).unwrap_or(&Value::Null),
                    format!("{path}.{key}"),
                ) {
                    return Some(diff);
                }
            }
        }
        Some(format!(
            "{path}: native={} source={}",
            left.to_string().chars().take(300).collect::<String>(),
            right.to_string().chars().take(300).collect::<String>()
        ))
    }
    let actual = json!(actual);
    assert!(
        actual == expected,
        "{}",
        difference(&actual, &expected, String::new()).unwrap()
    );
}
#[test]
fn actual_source_schemas_wait_limits_and_all_wake_guard_combinations_match() {
    use state::{Conversation, Finish, WakeGuard};
    assert_eq!(
        json!(helpers::schemas()),
        oracle(&[json!({"op":"schemas"})])[0]
    );
    let values = [
        Value::Null,
        json!(false),
        json!(true),
        json!(0),
        json!(-20),
        json!(5.5),
        json!(600),
        json!(9999),
        json!("0x20"),
        json!("Infinity"),
        json!("-Infinity"),
        json!("NaN"),
        json!([]),
        json!([12]),
        json!({}),
    ];
    let cases = values
        .iter()
        .map(|value| json!({"op":"waitLimit","args":{"timeout_seconds":value}}))
        .collect::<Vec<_>>();
    let expected = oracle(&cases);
    for (value, expected) in values.iter().zip(expected) {
        assert_eq!(
            state::wait_seconds(Some(value)),
            expected.as_f64().unwrap(),
            "{value}"
        );
    }
    let mut cases = vec![];
    for status in ["working", "done", "stopped", "failed"] {
        for by in ["", "user", "agent", "restart"] {
            for held in [false, true] {
                for reported in [false, true] {
                    for bits in 0..64 {
                        let guard = WakeGuard {
                            turn_active: bits & 1 != 0,
                            record_exists: bits & 2 != 0,
                            chat_exists: bits & 4 != 0,
                            unlocked: bits & 8 != 0,
                            agent: bits & 16 != 0,
                            model_ready: bits & 32 != 0,
                        };
                        cases.push(json!({"op":"wake","helper":{"id":"h1","title":"Owned","task":"Only owned state","state":status,"stoppedBy":by,"reported":reported},"held":held,"guard":{"turn_active":guard.turn_active,"record_exists":guard.record_exists,"chat_exists":guard.chat_exists,"unlocked":guard.unlocked,"agent":guard.agent,"model_ready":guard.model_ready}}));
                    }
                }
            }
        }
    }
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        let mut book = Conversation::default();
        book.spawn(
            &json!({"task_name":"Owned","message":"Only owned state"}),
            10000,
        )
        .unwrap();
        let by = case["helper"]["stoppedBy"].as_str().unwrap();
        if !by.is_empty() {
            book.stop_all(by);
        }
        match case["helper"]["state"].as_str().unwrap() {
            "done" => {
                book.finish("h1", Finish::Done, None, None, 10000);
            }
            "stopped" => {
                book.finish("h1", Finish::Stopped, None, None, 10000);
            }
            "failed" => {
                book.finish("h1", Finish::Failed, None, None, 10000);
            }
            _ => {}
        }
        if case["helper"]["reported"] == true {
            book.news(10000).unwrap();
        }
        book.held = case["held"] == true;
        let raw = &case["guard"];
        let guard = WakeGuard {
            turn_active: raw["turn_active"] == true,
            record_exists: raw["record_exists"] == true,
            chat_exists: raw["chat_exists"] == true,
            unlocked: raw["unlocked"] == true,
            agent: raw["agent"] == true,
            model_ready: raw["model_ready"] == true,
        };
        let ready = book.wake_ready(guard);
        assert_eq!(
            json!({"ready":ready,"resumed":if ready{1}else{0}}),
            expected,
            "{case}"
        );
    }
}
