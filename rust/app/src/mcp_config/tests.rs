use crate::mcp_config;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

#[test]
fn source_mcp_argument_normalization_import_and_form_maps_match() {
    let mut cases = Vec::new();
    for value in [
        Value::Null,
        json!(false),
        json!(42),
        json!(""),
        json!("  -y server /project "),
        json!(r#"-y "two words" 'single words' plain"#),
        json!(r#""C:\tools\server" "--name=a\"b" 'keep\slash' tail\"#),
        json!("'' \"\" one\"two\"three 'unfinished"),
        json!("a\u{feff}b\u{85}c\u{2028}d"),
        json!(["",null,false,42,1e21,["a","b"],{"key":"value"}]),
    ] {
        cases.push(json!({"kind":"args","value":value}));
    }
    for value in [
        json!({}),json!({"command":" /usr/bin/example/ "}),
        json!({"url":"https://Example.com/path"}),json!({"url":"mailto:user@example.com"}),
        json!({"url":"not valid"}),json!({"url":"  ","enabled":0}),
        json!({"name":"\u{feff}Named\u{feff}","command":"tool","id":42,"trusted":true}),
        json!({"command":"tool","transport":"sse","args":"--flag 'quoted words'","disabledTools":["",null,42,42,false,"a","a"]}),
        json!({"env":{"  A  ":null,"B":false,"C":[1,null],"D":{"x":true},"__proto__":"ignored"},"headers":{"A":1e-7},"source":42}),
        serde_json::from_str(r#"{"env":{" 1":"last numeric collision","1":"first numeric value","10":"ten","2":"two"}}"#).unwrap(),
    ] { cases.push(json!({"kind":"normalize","value":value})); }
    for value in [
        json!({"mcpServers":{"file":{"command":"npx","args":"-y 'some server'","env":{"KEY":"fixture-only"}}}}),
        json!({"servers":{"web":{"type":"http","serverUrl":"http://127.0.0.1/mcp","disabled":true}}}),
        json!({"mcp":{"legacy":{"type":"sse","httpUrl":"https://example.org/sse","environment":{"A":true}}}}),
        json!([{"name":"Array cmd","command":["python3","-u","server.py"],"args":"--extra \"two words\""},{"name":"URL","url":"https://example.org/mcp"}]),
        json!({"command":"tool","enabled":false,"cwd":" /project ","headers":{"X-Fixture":42}}),
        json!({"mcpServers":{"ignore":null,"ignore_array":[],"missing":{},"valid":{"command":"tool"}}}),
        json!({"mcpServers":[],"servers":{"ignored":{"command":"tool"}},"command":"outer"}),
        json!({"mcpServers":{},"servers":{"ignored":{"command":"tool"}}}),
        serde_json::from_str(r#"{"mcpServers":{"10":{"command":"ten"},"2":{"command":"two"},"name":{"command":"named"},"1":{"command":"one"}}}"#).unwrap(),
        json!({"url":"https://example.org","command":["","not-used"],"env":{},"environment":{"ignored":"yes"}}),
        json!(null),json!(42),json!("not a configuration"),
    ] { cases.push(json!({"kind":"import","value":value})); }
    for (value, sep) in [
        (
            "A=first\n A = last \n# ignored\nEMPTY=\n=skip\nnot a field\n__proto__=ignored",
            "=",
        ),
        (
            "Authorization: Bearer fixture-only\r\nX-URL: https://example.org/a:b\n# ignored\nBad",
            " :",
        ),
        (
            "\u{feff}A\u{feff}=\u{feff}value\u{feff}\nA=last\n\u{85}B=x\u{85}",
            "=",
        ),
    ] {
        cases.push(json!({"kind":"maps","value":value,"sep":sep.trim()}));
    }
    for text in [
        "",
        "\u{feff}{\"command\":\"tool\"}\u{feff}",
        "{broken",
        "[]",
        "null",
    ] {
        cases.push(json!({"kind":"import_text","value":text}));
    }
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let input =
        std::env::temp_dir().join(format!("scoria-mcp-config-{}.json", uuid::Uuid::new_v4()));
    fs::write(&input, serde_json::to_vec(&cases).unwrap()).unwrap();
    let result = Command::new("node")
        .arg(source.join("rust/app/tests/support/mcp_config.cjs"))
        .arg(&source)
        .arg(&input)
        .output()
        .unwrap();
    fs::remove_file(input).unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&result.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        let native = match case["kind"].as_str().unwrap() {
            "args" => json!(mcp_config::parse_args(&case["value"])),
            "normalize" => {
                let config = mcp_config::normalize(&case["value"], Some("fixture-id"));
                assert!(!config.trusted);
                let mut value = serde_json::to_value(config).unwrap();
                value.as_object_mut().unwrap().remove("trusted");
                value
            }
            "maps" => json!(mcp_config::parse_map_lines(
                case["value"].as_str().unwrap(),
                case["sep"].as_str().unwrap().chars().next().unwrap()
            )),
            kind => {
                let text = if kind == "import_text" {
                    case["value"].as_str().unwrap().to_owned()
                } else {
                    case["value"].to_string()
                };
                mcp_config::parse_import_json(&text)
                    .map(|value| json!(value))
                    .unwrap_or_else(|_| json!({"error":true}))
            }
        };
        assert_eq!(native, expected, "case {case}");
    }
}

#[test]
fn new_import_identity_and_trust_are_application_owned() {
    let raw = json!({"command":"unused-fixture-command","trusted":true});
    let first = mcp_config::normalize(&raw, None);
    let second = mcp_config::normalize(&raw, None);
    assert_ne!(first.id, second.id);
    assert!(uuid::Uuid::parse_str(&first.id).is_ok());
    assert!(!first.trusted && !second.trusted);
}
