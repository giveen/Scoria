#[path = "../src/rate_limits.rs"]
mod rate_limits;
use rate_limits::Style;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

#[test]
fn actual_original_header_parsers_and_usage_rate_normalization_match() {
    let now = 1798859045000_i64;
    let mut headers = vec![
        json!({}),
        json!({"$throws":true}),
        json!({"$duplicate":true}),
        json!({"x-ratelimit-remaining-requests":"0","x-ratelimit-limit-requests":""}),
        json!({"x-ratelimit-remaining-tokens":"-3","x-ratelimit-limit-tokens":" 0x10 "}),
    ];
    for reset in [
        "0",
        "0.1",
        "0.49",
        "0.5",
        "1.5",
        "1e2",
        "+5",
        "-1",
        ".5",
        "1.",
        "1m2.5s",
        "1d 2h 3m 4.5s",
        "1d 1..2s",
        "1..2s",
        ".5s",
        "1 h",
        "1m 2h",
        "1s 2m",
        "1M",
        "1m\u{a0}2s",
        "1m\u{85}2s",
        "1m\u{feff}2s",
        "Wed, 02 Jan 2028 03:04:05 GMT",
        "Sunday, 02-Jan-28 03:04:05 GMT",
        "Sun Jan  2 03:04:05 2028",
        "2028-01-02T03:04:05.500Z",
        "2027-01-02T03:04:05.100Z",
        "2027-01-02T03:04:05.500Z",
        "2027-01-02T03:04:04.999Z",
        "2028-01-02T03:04:05+05:30",
        "2028-01-02",
        "2028-01-02T03:04:05",
        "2027-03-14T02:30:00",
        "2027-11-07T01:30:00",
        "2027-11-07 01:30:00.1234567",
        "2028-01",
        "2028-02-30",
        "2028-01-02T24:00:00.000Z",
        "2028-01-02T24:00:00.0001Z",
        "2028-01-02T03:04Z",
        "2028-01-02T03:04:05.1234567Z",
        "2028-01-02T23:59:60Z",
        "01/02/2028",
        "2000-01-01T00:00:00Z",
        "not a reset",
    ] {
        headers.push(json!({"x-ratelimit-remaining-requests":"12","x-ratelimit-limit-requests":"100","x-ratelimit-reset-requests":reset}));
    }
    for remaining in [
        "", " ", "\u{feff}", "0", "-1", "+2", "1.5", "1e2", "0x10", "0b11", "0o10", "NaN",
        "Infinity", "inf", "1..2", "\u{85}",
    ] {
        headers.push(json!({"x-ratelimit-remaining-tokens":remaining,"x-ratelimit-limit-tokens":"","x-ratelimit-reset-tokens":"1s"}));
    }
    headers.push(json!({"X-RateLimit-Remaining-Requests":"1","X-RateLimit-Reset-Requests":"2m"}));
    let rates = vec![
        Value::Null,
        json!({}),
        json!({"requests":{}}),
        json!({"requests":{"left":null}}),
        json!({"requests":{"left":"","limit":null,"resetAfterSec":"0.1"}}),
        json!({"requests":{"left":"0x10","limit":"20","resetAfterSec":-1},"tokens":{"left":2,"limit":"NaN","resetAfterSec":"Infinity"}}),
        json!({"tokens":{"left":true,"limit":false,"resetAfterSec":"1e2"}}),
        json!({"requests":{"left":[],"limit":["8"],"resetAfterSec":["2"]},"ignored":{"left":100}}),
        json!({"requests":{"left":"Infinity"},"tokens":{"left":"bad"}}),
        json!({"requests":false,"tokens":"text"}),
    ];
    let dir = std::env::temp_dir().join(format!("scoria-rate-reference-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).unwrap();
    let input = dir.join("input.json");
    fs::write(
        &input,
        json!({"now":now,"headers":headers,"rates":rates}).to_string(),
    )
    .unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf();
    let output = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/rate_limits.cjs"
        ))
        .arg(root)
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Value = serde_json::from_slice(&output.stdout).unwrap();
    fs::remove_dir_all(dir).unwrap();
    for (index, item) in headers.iter().enumerate() {
        let get = |name: &str| {
            if item["$throws"] == true {
                None
            } else if item["$duplicate"] == true {
                (name == "x-ratelimit-remaining-requests").then(|| "12, 13".into())
            } else {
                item.as_object()
                    .unwrap()
                    .iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(name))
                    .and_then(|(_, value)| value.as_str())
                    .map(str::to_owned)
            }
        };
        let full = rate_limits::parse_at(get, Style::OpenAi, now).unwrap_or(Value::Null);
        let numeric = rate_limits::parse_at(get, Style::DeepSeek, now).unwrap_or(Value::Null);
        assert_eq!(
            full, original["parsed"][index]["openai"],
            "OpenAI case{index}: {item}"
        );
        assert_eq!(
            full, original["parsed"][index]["openrouter"],
            "OpenRouter case{index}: {item}"
        );
        assert_eq!(
            numeric, original["parsed"][index]["deepseek"],
            "DeepSeek case{index}: {item}"
        );
    }
    for (index, value) in rates.iter().enumerate() {
        assert_eq!(
            rate_limits::clean(value, now).unwrap_or(Value::Null),
            original["cleaned"][index],
            "Usage.rates case{index}: {value}"
        );
    }
}

#[test]
fn actual_http_header_adapter_preserves_style_specific_rounding() {
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert("x-ratelimit-remaining-requests", "12".parse().unwrap());
    headers.insert("x-ratelimit-reset-requests", "0.1".parse().unwrap());
    assert_eq!(
        rate_limits::from_headers(&headers, Style::OpenAi),
        Some(json!({"requests":{"left":12,"limit":null}}))
    );
    assert_eq!(
        rate_limits::from_headers(&headers, Style::DeepSeek),
        Some(json!({"requests":{"left":12,"limit":null,"resetAfterSec":0}}))
    );
    headers.append("x-ratelimit-remaining-requests", "13".parse().unwrap());
    assert!(rate_limits::from_headers(&headers, Style::OpenAi).is_none());
    assert!(rate_limits::from_headers(&headers, Style::DeepSeek).is_none());
}
