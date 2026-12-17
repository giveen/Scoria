use scoria::basalt_card;
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let file =
        std::env::temp_dir().join(format!("scoria-basalt-card-{}.json", uuid::Uuid::new_v4()));
    std::fs::write(&file, serde_json::to_vec(cases).unwrap()).unwrap();
    let output = Command::new("node")
        .arg("tests/support/basalt_card.cjs")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
#[test]
fn source_telemetry_rounding_memory_and_model_controls() {
    let mut cases = Vec::new();
    for value in [
        Value::Null,
        json!(-0.5),
        json!(-0.01),
        json!(0),
        json!(0.5),
        json!(1.25),
        json!(1.35),
        json!(999.5),
        json!(1000),
        json!(999999),
        json!(1000000),
        json!(1e22),
    ] {
        for digits in [0, 1] {
            cases.push(json!({"kind":"number","value":value,"digits":digits}))
        }
        cases.push(json!({"kind":"bytes","value":value}));
    }
    for response in [
        json!(null),
        json!({"ok":false}),
        json!({"ok":true,"metrics":{}}),
        json!({"ok":true,"metrics":{"decodeTps":12.25,"prefillTps":500.5,"running":2,"waiting":3,"promptTokens":20000,"genTokens":3000,"prefixHitTokens":5000,"cacheParked":4,"cacheBytes":2147483648u64,"gpuMemUsedBytes":8589934592u64,"gpuMemTotalBytes":17179869184u64,"gpuUtilRatio":0.875,"gpuTempC":60.5,"gpuPowerWatts":345.5,"ramUsedBytes":1073741824u64,"ramTotalBytes":4294967296u64,"ttftAvgMs":250.5}}),
        json!({"ok":true,"metrics":{"promptTokens":2,"prefixHitTokens":3,"gpuMemUsedBytes":99,"gpuMemTotalBytes":2,"ramUsedBytes":99,"ramTotalBytes":2}}),
    ] {
        cases.push(json!({"kind":"metrics","response":response}));
    }
    for state in ["loaded", "loading", "unloaded", "error", ""] {
        cases.push(json!({"kind":"models","response":{"ok":true,"data":{"models":[{"id":"owned","status":{"value":state}}]}}}));
    }
    cases.push(json!({"kind":"models","response":{"ok":false,"data":{"models":[{"id":"owned"}]}}}));
    let expected = oracle(&cases);
    for (case, want) in cases.iter().zip(expected) {
        let got = match case["kind"].as_str().unwrap() {
            "number" => json!(basalt_card::number(
                case["value"].as_f64(),
                case["digits"].as_u64().unwrap() as u32
            )),
            "bytes" => json!(basalt_card::bytes(case["value"].as_f64())),
            "models" => json!(basalt_card::models(&case["response"])),
            _ => basalt_card::metrics(&case["response"]),
        };
        assert_eq!(got, want, "{case}");
    }
}
#[test]
fn reserve_input_matches_actual_source_number_coercion() {
    let cases = [
        "", "  ", "4096", "4096.5", "-1", "bad", "Infinity", "0x1000",
    ]
    .map(|raw| json!({"kind":"reserve","raw":raw}));
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        match basalt_card::reserve(case["raw"].as_str().unwrap()) {
            Ok(value) => {
                assert_eq!(want["ok"], true);
                assert_eq!(
                    value,
                    want.pointer("/data/reserve_mib").and_then(Value::as_f64)
                );
            }
            Err(error) => {
                assert_eq!(want["ok"], false);
                assert_eq!(want["error"], error);
            }
        }
    }
}
