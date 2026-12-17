use scoria::{
    permissions::Mode,
    rules::{
        HookContext, StepContext, as_claude, from_claude, identity_place, input_of, paths_in,
        step_facts,
    },
};
#[allow(dead_code)]
#[path = "../src/js_value.rs"]
mod js_value;
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

fn compare(cases: &[Value]) {
    eprintln!(
        "Comparing {} cases with actual Source Rules functions",
        cases.len()
    );
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut process = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules-facts.cjs"))
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(cases).unwrap().as_bytes())
        .unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let source: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(source.len(), cases.len());
    for (test, expected) in cases.iter().zip(source) {
        let mut calls = vec![];
        let mut place = |value: Option<&Value>| {
            calls.push(value.cloned().unwrap_or(json!({"undefined":true})));
            let text = value.map(js_value::string).unwrap_or("undefined".into());
            match test["place"].as_str() {
                Some("prefix") => Some(json!(format!("/shown/{text}"))),
                Some("drop") => None,
                Some("shape") => Some(match value {
                    None => json!("MISSING"),
                    Some(Value::Null) => json!("NULL"),
                    Some(v) => json!({"display":v}),
                }),
                Some("stateful") => Some(json!(format!("[{}]{text}", calls.len()))),
                _ => value.cloned(),
            }
        };
        let context = &test["context"];
        let value = match test["op"].as_str().unwrap() {
            "as" => as_claude(test["name"].as_str().unwrap(), &test["args"], &mut place),
            "from" => from_claude(
                test["name"].as_str().unwrap(),
                &test["input"],
                &test["args"],
            ),
            "paths" => json!(paths_in(&test["command"], &mut place)),
            "step" => step_facts(
                test["name"].as_str().unwrap(),
                &test["args"],
                StepContext {
                    cwd: context["cwd"].as_str().unwrap_or_default(),
                    element: context.get("element"),
                    risky: context.get("risky").is_some_and(js_value::truthy),
                },
                &mut place,
            ),
            "input" => input_of(
                test["event"].as_str().unwrap(),
                &test["facts"],
                HookContext {
                    chat: context["chat"].as_str().unwrap_or_default(),
                    cwd: context["cwd"].as_str().unwrap_or_default(),
                    mode: Mode::saved(context["mode"].as_str().unwrap_or_default()),
                    effort: context.get("effort"),
                    agent: context.get("agent"),
                },
            ),
            _ => panic!("Unknown case"),
        };
        let actual = json!({"value":js_value::normalized(value),"calls":calls});
        assert_eq!(actual, expected, "Source case: {test}");
    }
}

#[test]
fn tool_aliases_and_step_facts_match_actual_source() {
    let names = [
        "run_powershell",
        "run_bash",
        "run_zsh",
        "git",
        "read_file",
        "write_file",
        "edit_file",
        "list_files",
        "web_search",
        "fetch_url",
        "ask_user",
        "helper",
        "browser_navigate",
        "browser_tabs",
        "browser_download",
        "pdf_pages",
        "video_frames",
        "custom_tool",
        "Bash",
        "PowerShell",
    ];
    let args = json!([{},null,false,[],"abc",{"path":null},{"path":"drop","file_path":"stale","save_to":"~/out"},{"path":"src/a.js","offset":0,"limit":2,"content":null,"old_string":false,"new_string":0,"replace_all":[]},{"command":"git push C:\\work\\a; echo ~/b","description":"é😀","timeout":1.5},{"command":false,"description":[],"timeout":"not numeric"},{"command":7,"description":null,"timeout":"Infinity"},{"args":["push","a b",null,false,3,{},[1,"a b"]]},{"query":["a","b"],"url":"https://www.EXAMPLE.com:443/a?b","content":null,"new_string":false},{"url":"http://www.example.com:8080","save_to":"~/download","path":"~/browser"},{"questions":{},"task":false,"prompt":7,"name":"","description":"fallback","kind":false}]);
    let mut cases = vec![];
    for name in names {
        for args in args.as_array().unwrap() {
            for place in ["identity", "prefix", "drop", "shape", "stateful"] {
                cases.push(json!({"op":"as","name":name,"args":args,"place":place}));
                cases.push(json!({"op":"step","name":name,"args":args,"place":place,"context":{"cwd":"C:\\work","element":"button Pay now","risky":true}}));
            }
        }
    }
    compare(&cases);
}
#[test]
fn rewritten_inputs_preserve_opaque_args_and_missing_null_falsy_fields() {
    let names = [
        "run_bash",
        "run_powershell",
        "run_zsh",
        "git",
        "write_file",
        "edit_file",
        "read_file",
        "web_search",
        "fetch_url",
        "browser_click",
        "pdf_pages",
        "helper",
        "custom",
    ];
    let inputs = json!([null,false,0,"bad",[],[1,null],{}, {"command":null},{"command":false},{"command":"git push \"space name\" origin"},{"command":"\"git\" push"},{"command":"git \"line\nfeed\""},{"command":"git x\u{feff}y\u{85}z"},{"file_path":null,"content":null,"old_string":null,"new_string":null,"replace_all":null},{"file_path":false,"content":false,"old_string":0,"new_string":"","replace_all":false},{"file_path":"/new","content":7,"new_string":false,"query":"changed","url":"https://new","future":{"n":1}},{"query":0,"url":false}]);
    let args = json!({"path":"/old","content":"keep","old_string":"old","new_string":"new","replace_all":true,"command":false,"args":["status"],"query":"old query","url":"https://old","unknown":{"opaque":[1,null,"é😀"]}});
    let mut cases = vec![];
    for name in names {
        for input in inputs.as_array().unwrap() {
            cases.push(json!({"op":"from","name":name,"args":args,"input":input}));
        }
    }
    compare(&cases);
}
#[test]
fn source_path_regex_url_hosts_and_missing_mappers_are_characterized() {
    let commands = json!([
        null,
        false,
        0,
        {},
        [],
        "/unix/a '/unix/b' \"/unix/c\"",
        "C:\\work\\a ~/a ~\\b",
        "'C:\\space name\\a' \"D:/space name/a\"",
        "\\\\server\\share\\file \\\\\\server\\share\\file",
        "\"C:\\open path",
        "C:/a|D:/b;E:/c&F:/d<G:/e>H:/f`I:/g",
        "C:/a\u{85}b C:/c\u{feff}d",
        "xC:/a C:/a C:/b",
        "~/ ~/a ~/a",
        "\"C:/a\\\"tail\" 'C:/quoted`pipe|ok'",
        ["C:/a", "~/b"]
    ]);
    let mut cases = vec![];
    for command in commands.as_array().unwrap() {
        for place in ["identity", "prefix", "drop", "shape"] {
            cases.push(json!({"op":"paths","command":command,"place":place}));
        }
    }
    for url in [
        "www.example.com/a",
        "https://www.EXAMPLE.com:443/a",
        "http://www.example.com:81",
        "http://[::1]:80/a",
        "https://[::1]:444/a",
        "mailto:user@example.com",
        "file://localhost/a",
        "custom://www.Example:99/a",
        "web+app://host/a",
        "http://%invalid",
        "127.1",
        "2130706433",
        "éxample.org",
        "//www.example.org/a",
        "C:\\work\\a",
        "",
    ] {
        cases.push(json!({"op":"step","name":"browser_navigate","args":{"url":url,"save_to":"~/a"},"context":{}}));
    }
    for path in [
        json!({}),
        json!({"path":null}),
        json!({"path":false}),
        json!({"path":"drop","file_path":"old"}),
    ] {
        for name in ["read_file", "write_file", "pdf_pages", "video_frames"] {
            cases.push(json!({"op":"as","name":name,"args":path,"place":"identity"}));
            cases.push(json!({"op":"as","name":name,"args":path,"place":"drop"}));
        }
    }
    compare(&cases);
}
#[test]
fn handler_input_uses_event_metadata_and_source_extra_precedence() {
    let events = scoria::rules::schema()["events"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .chain(["Unknown"]);
    let facts = json!([{}, {"tool":"git","tool_name":"Bash","tool_input":{"command":"git status"},"tool_use_id":"call-1"},{"tool":false,"tool_name":null,"tool_input":null,"tool_use_id":0,"extra":{"tool_name":"overridden","tool_use_id":"extra-id","session_id":"extra-chat","cwd":"extra-cwd","permission_mode":"extra-mode","openghost":"must be replaced"}},{"extra":[1,null,"x"]},{"extra":"abc"}]);
    let contexts = json!([{}, {"chat":"chat-1","cwd":"C:\\work","mode":"ask"},{"chat":"chat-2","cwd":"/project","mode":"auto","effort":"high","agent":{"id":"helper-1","type":"explore"}},{"chat":"","cwd":"","mode":"full","effort":0,"agent":{}},{"chat":"a","cwd":"/a","mode":"unknown","effort":[],"agent":{"id":null,"type":false}}]);
    let mut cases = vec![];
    for event in events {
        for facts in facts.as_array().unwrap() {
            for context in contexts.as_array().unwrap() {
                cases.push(json!({"op":"input","event":event,"facts":facts,"context":context}));
            }
        }
    }
    compare(&cases);
}
#[test]
fn mapper_missing_and_null_are_distinct_and_rewrites_preserve_unknown_fields() {
    let missing = as_claude("read_file", &json!({}), identity_place);
    let null = as_claude("read_file", &json!({"path":null}), identity_place);
    assert!(missing["tool_input"].get("file_path").is_none());
    assert!(null["tool_input"].get("file_path").unwrap().is_null());
    let mapped = as_claude("read_file", &json!({}), |value| {
        Some(json!(if value.is_none() {
            "missing"
        } else {
            "present"
        }))
    });
    assert_eq!(mapped["tool_input"]["file_path"], "missing");
    let args = json!({"path":"old","content":"kept","unknown":{"native":[1,2]}});
    let rewritten = from_claude("write_file", &json!({"content":null}), &args);
    assert_eq!(rewritten["content"], Value::Null);
    assert_eq!(rewritten["path"], "old");
    assert_eq!(rewritten["unknown"], args["unknown"]);
    assert!(paths_in(&json!("/unix/absolute/file"), identity_place).is_empty());
    assert!(paths_in(&json!(r"\\server\share\file"), identity_place).is_empty());
    assert_eq!(
        paths_in(&json!(r"\\\server\share\file"), identity_place),
        vec![Some(json!(r"\\\server\share\file"))]
    );
}
