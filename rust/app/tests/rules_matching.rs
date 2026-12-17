use scoria::rules::{Matcher, command_parts};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
    time::Instant,
};

#[test]
fn original_rule_matchers_conditions_permissions_and_events_match() {
    let mut cases = vec![];
    for matcher in [
        "",
        "*",
        "Bash|Write,Edit",
        "Bash Push",
        "^mcp__browser__.*",
        "(?<=git )push",
        "(.)\\1",
        r"\2",
        r"\q",
        "^.$",
        "^..$",
        "[",
        "Bash*",
        "\u{feff}Bash\u{feff}",
    ] {
        for values in [
            json!([]),
            json!([null]),
            json!(["Bash"]),
            json!(["bash", "Write"]),
            json!(["mcp__browser__navigate"]),
            json!(["git push"]),
            json!(["aa", "2"]),
            json!(["😀"]),
            json!(["\n", "q"]),
            json!([true, 2.0, {}, []]),
        ] {
            cases.push(json!({"op":"matches","matcher":matcher,"values":values}));
        }
    }
    let values = [
        json!("git push origin main"),
        json!("cd x && git push"),
        json!("A=1 echo ok; B=2 git push"),
        json!("C:\\Users\\DS\\secret.env"),
        json!("/project/secret.env"),
        json!("www.bank.example"),
        json!("ẞİΣ"),
        json!("😀\n"),
        json!(""),
        json!(true),
        json!(false),
        json!(2.0),
        json!(1e21),
    ];
    for field in ["command", "path", "site", "risky", "missing"] {
        for value in &values {
            for op in [
                "inFolder",
                "is",
                "isNot",
                "contains",
                "notContains",
                "startsWith",
                "endsWith",
                "matches",
                "regex",
                "isOn",
            ] {
                for want in [
                    "git push",
                    "*.env",
                    "DS",
                    "C:/Users/DS",
                    "/project",
                    "bank",
                    "true",
                    "^(?=.*secret).*",
                    r"(.)\1",
                    "[",
                    "",
                    "2",
                    "1e+21",
                ] {
                    cases.push(json!({"op":"holds","condition":{"field":field,"op":op,"value":want},"facts":{field:value}}));
                }
            }
        }
    }
    let facts = [
        json!({"tool_name":"Bash","tool":"git","command":"A=1 cd repo && git push origin main"}),
        json!({"tool_name":"PowerShell","command":"Join-Path $HOME 'Desktop\\DS'","path":"C:/work","paths":["C:/work"]}),
        json!({"tool_name":"Read","tool":"read_file","path":"C:/Users/me/secret.env","paths":["C:/Users/me/secret.env","C:/elsewhere/other.txt"]}),
        json!({"tool_name":"Read","path":"/project/secret.env","paths":["/project/secret.env","/public/a.txt"]}),
        json!({"tool_name":"WebFetch","tool":"fetch_url","url":"https://www.bank.example/path","site":"bank.example"}),
        json!({"tool_name":"mcp__browser__click","tool_input":{"text":"secret"}}),
        json!({"tool_name":"Other","tool_input":{"2":2.0,"1":1e-6,"last":true}}),
    ];
    for facts in &facts {
        for rule in [
            "Bash",
            "Bash(*)",
            "Bash(git push*)",
            "PowerShell(*DS*)",
            "Read(*.env)",
            "Read(/project/**)",
            "Read(**/secret.env)",
            "WebFetch(domain:*bank*)",
            "WebFetch(https://*)",
            "mcp__browser__click(*secret*)",
            "Other(*1*)",
            "Bash([)",
            "Bash(foo\nbar)",
            "invalid-name",
            "Tool(",
            "",
        ] {
            cases.push(json!({"op":"permitted","rule":rule,"facts":facts}));
        }
        for op in ["inFolder", "is", "isNot", "notContains", "matches"] {
            cases.push(json!({"op":"holds","condition":{"field":"path","op":op,"value":"C:/Users/me"},"facts":facts}));
            cases.push(json!({"op":"holds","condition":{"field":"path","op":op,"value":"C:/Users/DS"},"facts":facts}));
        }
        for event in [
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "SessionStart",
            "PreCompact",
            "Stop",
            "Unknown",
        ] {
            for on in [json!(true), json!(false), json!(0)] {
                cases.push(json!({"op":"applies","event":event,"facts":facts,"rule":{"event":event,"on":on,"matcher":"Bash|Read","if":[{"field":"path","op":"contains","value":"secret"}]}}));
            }
        }
    }
    for command in [
        "A=1 B=two git push",
        "A= git push",
        "A=1",
        "A=1\u{a0}git push",
        "A=1\u{85}git push",
        "A=1\u{feff}git push",
        "echo x && git push; cat f | wc -l\nexit",
        "echo 'a;b' || echo ok",
        "",
        "A==v cmd",
    ] {
        cases.push(json!({"op":"parts","command":command}));
    }
    cases.push(json!({"op":"permitted","rule":"Other({\"1\":0.000001,\"2\":2,\"last\":true})","facts":{"tool_name":"Other","tool_input":{"2":2.0,"1":1e-6,"last":true}}}));
    cases.push(json!({"op":"permitted","rule":"Other({\"x\":1e+21})","facts":{"tool_name":"Other","tool_input":{"x":1e21}}}));
    for field in [
        json!("command"),
        json!(["command"]),
        json!("path"),
        json!(["path"]),
    ] {
        for op in [
            "inFolder",
            "is",
            "isNot",
            "contains",
            "notContains",
            "startsWith",
            "endsWith",
            "matches",
            "regex",
            "isOn",
        ] {
            for op in [json!(op), json!([op])] {
                for facts in [
                    json!({"command":"A=1 cd site && git push; echo okay","path":"/work/my.env","paths":["/work/my.env"]}),
                    json!({"command":"Join-Path $HOME 'Desktop\\DS'","path":"C:/work","paths":["C:/work","C:/Desktop/DS/file"]}),
                    json!({"command":"Join-Path $HOME 'Desktop\\DS'","path":"C:/work","paths":["C:/work"]}),
                ] {
                    let want = if op == "regex" || op == json!(["regex"]) {
                        "git|DS|env"
                    } else if op == "matches" || op == json!(["matches"]) {
                        "*.env"
                    } else if op == "inFolder" || op == json!(["inFolder"]) {
                        "C:/Desktop/DS"
                    } else {
                        "git push"
                    };
                    cases.push(json!({"op":"holds","condition":{"field":field,"op":op,"value":want},"facts":facts}));
                }
            }
        }
    }
    assert_eq!(cases.len(), 9171);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules_matching.cjs"))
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
    let cancel = AtomicBool::new(false);
    for (case, expected) in cases.iter().zip(expected) {
        let mut matcher = Matcher::new(&cancel);
        let result = match case["op"].as_str().unwrap() {
            "matches" => json!(
                matcher
                    .matches(&case["matcher"], case["values"].as_array().unwrap())
                    .unwrap()
            ),
            "holds" => json!(matcher.holds(&case["condition"], &case["facts"]).unwrap()),
            "permitted" => json!(matcher.permitted(&case["rule"], &case["facts"]).unwrap()),
            "applies" => json!(
                matcher
                    .applies(
                        &case["rule"],
                        case["event"].as_str().unwrap(),
                        &case["facts"]
                    )
                    .unwrap()
            ),
            "parts" => json!(command_parts(&case["command"])),
            _ => unreachable!(),
        };
        assert_eq!(result, expected, "{case}");
    }
}

#[test]
fn matching_budget_cancel_deadline_and_size_errors_are_distinct_from_no_match() {
    let cancel = AtomicBool::new(false);
    let mut m = Matcher::new(&cancel);
    assert!(
        m.regex(r"^(a+)+$", false, &("a".repeat(40) + "!"))
            .unwrap_err()
            .to_string()
            .contains("budget")
    );
    assert!(!m.regex("[", false, "text").unwrap());
    assert!(m.regex(&"a".repeat(8193), false, "text").is_err());
    assert!(m.regex("a", false, &"a".repeat(1024 * 1024 + 1)).is_err());
    cancel.store(true, std::sync::atomic::Ordering::Release);
    assert!(m.matches(&json!("*"), &[]).is_err());
    let cancel = AtomicBool::new(false);
    assert!(
        Matcher::with_deadline(&cancel, Instant::now())
            .matches(&json!("*"), &[])
            .is_err()
    );
}
