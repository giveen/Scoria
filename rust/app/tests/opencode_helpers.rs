#[allow(dead_code)]
#[path = "../src/opencode/helpers.rs"]
mod helpers;
#[allow(dead_code)]
#[path = "../src/js_value.rs"]
mod js_value;
#[allow(dead_code)]
#[path = "../src/opencode/state.rs"]
mod state;
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command};

#[test]
fn original_catalogue_sessions_and_converters_match() {
    let mut cases = Vec::new();
    let model = json!({"id":"claude-paid","type":"chat","canonical_id":"anthropic/claude","limit":{"input":200000,"output":64000},"modalities":{"input":["text/plain","image/png"]},"capabilities":{"reasoning":{"supported":true,"toggle":true,"effort":["high","low","custom","high"]},"tools":{"supported":true},"service_tier":["priority"]},"cost":{"text":{"input":{"price":3,"cache":{"read":0.3,"write":3.75},"overrides":[{"when":{"context":{"gt":200000.2}},"price":6},{"when":{"context":{"gt":400000}},"price":2}]},"output":{"price":15,"overrides":[{"when":{"context":{"gt":200000.2}},"price":30},{"when":{"context":{"gt":500000}},"price":45}]}}},"api":{"messages":{"base_url":"http://localhost/anthropic/v1///"},"responses":{"base_url":"http://localhost/openai/v1","compatibility":{"reasoning_field":"thinking"}}}});
    for provider in ["opencode", "opencode-go"] {
        cases.push(json!({"kind":"describe","provider":provider,"model":model}));
    }
    for price in [
        json!(0),
        json!("0"),
        Value::Null,
        json!(false),
        json!(-1),
        json!("invalid"),
        json!(2),
    ] {
        let mut m = model.clone();
        m["cost"]["text"]["input"]["price"] = price;
        cases.push(json!({"kind":"paid","model":m}));
        cases.push(json!({"kind":"pricing","cost":m["cost"]}));
    }
    for id in ["paid", "paid-FREE", ""] {
        let mut m = model.clone();
        m["id"] = json!(id);
        cases.push(json!({"kind":"paid","model":m}));
    }
    for recommended in ["responses", "generate-content", "unknown", "messages"] {
        let mut m = model.clone();
        m["recommended_api"] = json!(recommended);
        cases.push(json!({"kind":"route","model":m}));
    }
    for reasoning in [
        Value::Null,
        json!({"supported":true}),
        json!({"supported":true,"toggle":true}),
        json!({"supported":true,"effort":["max","none","high","custom","high"]}),
        json!({"supported":true,"toggle":true,"effort":["low","high"]}),
    ] {
        for route in ["messages", "responses", "generate-content"] {
            let mut m = model.clone();
            m["capabilities"]["reasoning"] = reasoning.clone();
            cases.push(json!({"kind":"efforts","model":m,"route":route}));
        }
    }
    cases.push(json!({"kind":"pricing","cost":{"text":{"input":{"price":2,"overrides":[{"when":{"context":{"gt":1e25}},"price":4},{"when":{"context":{"gt":2e25}},"price":8}]},"output":{"overrides":[{"when":{"context":{"gt":1e25}},"price":12}]}}}}));
    for later in [json!({"price":"invalid"}), json!({"price":-1}), json!({})] {
        let mut later = later;
        later["when"] = json!({"context":{"gt":200000}});
        cases.push(json!({"kind":"pricing","cost":{"text":{"input":{"price":2},"output":{"price":4,"overrides":[{"when":{"context":{"gt":200000}},"price":8},later]}}}}));
    }
    let messages = json!([{"role":"system","content":[{"type":"text","text":"first"},{"type":"text","text":""},{"type":"image_url","text":"not text"},{"type":"text","text":"second"}]},{"role":"user","content":[{"type":"text","text":"ask"},{"type":"image_url","image_url":{"url":"data:image/png;base64,YQ=="}}]},{"role":"assistant","content":"answer","tool_calls":[{"id":"t1","function":{"name":"read","arguments":"{\"path\":\"x\"}"}}],"native":{"provider":"opencode","model":"model","reasoning":"private"}},{"role":"tool","tool_call_id":"t1","content":"done"},{"role":"assistant","content":"signed","native":{"provider":"opencode-gemini","model":"model","parts":[{"text":"signed thought","thought":true,"thoughtSignature":"opaque"},{"functionCall":{"id":"t2","name":"read","args":{}}}]}},{"role":"user","content":""}]);
    for vision in [true, false] {
        for name in ["model", "foreign"] {
            let request =
                json!({"provider":"opencode","model":name,"messages":messages,"vision":vision});
            cases.push(
                json!({"kind":"chat","request":request,"route":{"reasoningField":"reasoning"}}),
            );
            cases.push(json!({"kind":"gemini","request":request}));
        }
    }
    for session in [Value::Null, json!(""), json!("  explicit-chat  ")] {
        cases.push(json!({"kind":"session","request":{"provider":"opencode-go","model":"m","session":session,"messages":messages}}));
    }
    cases.push(json!({"kind":"session","request":{"provider":"opencode","model":"unicode","messages":[{"role":"user","content":{"9":1.0,"2":"é","a":"🚀"}}]}}));
    for schema in [
        json!({"$schema":"ignored","type":"object","additionalProperties":false,"properties":{"name":{"type":["null","string"]},"items":{"type":"array","items":{"oneOf":[{"type":"number"},{"type":"null"}]}},"bad":false},"required":["name"],"$defs":{"X":{}}}),
        json!({"type":["null"],"oneOf":[{"type":"integer"},null]}),
    ] {
        cases.push(json!({"kind":"schema","schema":schema}));
    }
    let fixture = std::env::temp_dir().join(format!(
        "scoria-opencode-helpers-{}.json",
        std::process::id()
    ));
    std::fs::write(&fixture, serde_json::to_vec(&cases).unwrap()).unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new("node")
        .arg("tests/support/opencode.cjs")
        .arg(root)
        .arg(&fixture)
        .output()
        .unwrap();
    std::fs::remove_file(fixture).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (index, (case, want)) in cases.iter().zip(expected).enumerate() {
        let request = &case["request"];
        let messages = request["messages"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        let actual = match case["kind"].as_str().unwrap() {
            "describe" => helpers::describe(case["provider"].as_str().unwrap(), &case["model"])
                .unwrap_or(Value::Null),
            "paid" => json!(helpers::paid_chat(&case["model"])),
            "route" => helpers::pick_route(&case["model"]).unwrap_or(Value::Null),
            "pricing" => helpers::pricing(&case["cost"]),
            "efforts" => helpers::efforts(&case["model"], case["route"].as_str().unwrap()),
            "session" => json!(helpers::session_id(
                request["provider"].as_str().unwrap(),
                request["model"].as_str().unwrap(),
                messages,
                request["session"].as_str()
            )),
            "schema" => helpers::clean_schema(&case["schema"]).unwrap_or(Value::Null),
            "chat" => json!(helpers::chat_convert(
                messages,
                request["provider"].as_str().unwrap(),
                request["model"].as_str().unwrap(),
                request["vision"] != false,
                case["route"]["reasoningField"].as_str().unwrap()
            )),
            "gemini" => helpers::gemini_convert(
                messages,
                request["model"].as_str().unwrap(),
                request["vision"] != false,
            ),
            _ => unreachable!(),
        };
        assert_eq!(actual, want, "case {index}: {case}");
    }
    assert!(cases.len() > 50);
}

#[test]
fn source_line_decoder_handles_byte_splits_invalid_rows_and_final_buffer() {
    let data = "event: ignored\r\ndata: nope\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"é🚀\"}}]}\r\ndata: {\"choices\":[{\"finish_reason\":\"stop\"}]}";
    let mut decoder = state::Lines::default();
    let mut output = state::State::new("opencode", "fixture", "reasoning_content", false);
    let mut deltas = String::new();
    for byte in data.bytes() {
        for event in decoder.push(&[byte], false).unwrap() {
            output
                .apply(event, &mut |delta| deltas.push_str(&delta))
                .unwrap();
        }
    }
    for event in decoder.push(&[], true).unwrap() {
        output
            .apply(event, &mut |delta| deltas.push_str(&delta))
            .unwrap();
    }
    assert_eq!(deltas, "é🚀");
    assert_eq!(output.finish().unwrap()["content"], "é🚀");
    let mut too_large = state::Lines::default();
    assert!(
        too_large
            .push(&vec![b'x'; 16 * 1024 * 1024 + 1], false)
            .unwrap_err()
            .to_string()
            .contains("16 MiB")
    );
    let mut invalid = state::State::new("opencode", "fixture", "reasoning_content", false);
    assert!(invalid.apply(Some(json!({"choices":[{"delta":{"tool_calls":[{"index":-1,"function":{"name":"write_file","arguments":"{}"}}]}}]})),&mut |_|{}).unwrap_err().to_string().contains("invalid tool index"));
}
