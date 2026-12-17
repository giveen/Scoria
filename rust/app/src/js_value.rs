//! JavaScript value coercion used by characterized provider and catalogue helpers.
use serde_json::{Value, json};
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(v) => *v,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.),
        Value::String(v) => !v.is_empty(),
        _ => true,
    }
}
pub fn string(value: &Value) -> String {
    match value {
        Value::String(v) => v.clone(),
        Value::Null => "null".into(),
        Value::Array(values) => values
            .iter()
            .map(|v| {
                if v.is_null() {
                    String::new()
                } else {
                    string(v)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
        Value::Number(v) => ryu_js::Buffer::new()
            .format(v.as_f64().unwrap_or_default())
            .to_owned(),
        _ => value.to_string(),
    }
}

/// JSON.stringify's binary64 number rendering and integer property-key ordering.
pub fn json_stringify(value: &Value) -> String {
    fn index(key: &str) -> Option<u32> {
        let n = key.parse::<u32>().ok()?;
        (n < u32::MAX && n.to_string() == key).then_some(n)
    }
    fn append(value: &Value, out: &mut String) {
        match value {
            Value::Number(_) => out.push_str(&string(value)),
            Value::Array(values) => {
                out.push('[');
                for (i, value) in values.iter().enumerate() {
                    if i > 0 {
                        out.push(',')
                    }
                    append(value, out)
                }
                out.push(']');
            }
            Value::Object(values) => {
                let mut numeric: Vec<_> = values
                    .keys()
                    .filter_map(|key| index(key).map(|n| (n, key)))
                    .collect();
                numeric.sort_unstable_by_key(|(n, _)| *n);
                out.push('{');
                let mut first = true;
                for key in numeric
                    .into_iter()
                    .map(|(_, key)| key)
                    .chain(values.keys().filter(|key| index(key).is_none()))
                {
                    if !first {
                        out.push(',')
                    }
                    first = false;
                    out.push_str(&serde_json::to_string(key).expect("JSON string"));
                    out.push(':');
                    append(&values[key], out);
                }
                out.push('}');
            }
            _ => out.push_str(&value.to_string()),
        }
    }
    let mut out = String::new();
    append(value, &mut out);
    out
}
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}
pub(crate) fn numeric(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Null => Some(0.),
        Value::Bool(v) => Some(if *v { 1. } else { 0. }),
        Value::Number(v) => v.as_f64(),
        Value::Array(_) => numeric(Some(&json!(string(value?)))),
        Value::String(raw) => {
            let raw = trim(raw);
            if raw.is_empty() {
                return Some(0.);
            }
            for (prefix, radix) in [
                ("0x", 16),
                ("0X", 16),
                ("0o", 8),
                ("0O", 8),
                ("0b", 2),
                ("0B", 2),
            ] {
                if let Some(digits) = raw.strip_prefix(prefix) {
                    if digits.is_empty() {
                        return None;
                    }
                    return digits.chars().try_fold(0., |n, c| {
                        Some(n * f64::from(radix) + f64::from(c.to_digit(radix)?))
                    });
                }
            }
            if matches!(raw, "Infinity" | "+Infinity") {
                return Some(f64::INFINITY);
            }
            if raw == "-Infinity" {
                return Some(f64::NEG_INFINITY);
            }
            if raw.to_ascii_lowercase().contains("inf") {
                return None;
            }
            raw.parse().ok().filter(|n: &f64| !n.is_nan())
        }
        _ => None,
    }
}
pub fn number(n: f64) -> Value {
    if n.fract() == 0. {
        if n >= 0. && n < u64::MAX as f64 {
            return json!(n as u64);
        }
        if n >= i64::MIN as f64 && n < i64::MAX as f64 {
            return json!(n as i64);
        }
    }
    json!(n)
}
pub fn normalized(value: Value) -> Value {
    match value {
        Value::Number(ref n) => number(n.as_f64().unwrap_or_default()),
        Value::Array(values) => Value::Array(values.into_iter().map(normalized).collect()),
        Value::Object(map) => {
            Value::Object(map.into_iter().map(|(k, v)| (k, normalized(v))).collect())
        }
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    #[test]
    fn builtin_javascript_string_and_json_coercion_match_numbers_arrays_and_key_order() {
        let mut values = vec![
            json!(null),
            json!(false),
            json!(true),
            json!("é😀\n\u{feff}"),
            json!([]),
            json!([null, 1.0, [null, 2.0], {}]),
            json!({"2":2.0,"1":1e-6,"last":true,"01":1,"4294967295":5,"4294967294":4}),
        ];
        for n in [
            -0.0,
            0.0,
            1.0,
            2.0,
            1e-7,
            1e-6,
            1e20,
            1e21,
            1.23e21,
            1000000000000000100.,
            f64::MIN_POSITIVE,
            f64::MAX,
            f64::from_bits(1),
        ] {
            values.push(json!(n));
        }
        let mut bits = 0x817bca5329abc167_u64;
        for _ in 0..512 {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            let n = f64::from_bits(bits);
            if n.is_finite() {
                values.push(json!(n));
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut child = Command::new("node")
            .arg(root.join("rust/app/tests/support/js_value.cjs"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(serde_json::to_string(&values).unwrap().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(values.len(), expected.len());
        for (value, expected) in values.iter().zip(expected) {
            assert_eq!(
                json!({"text":string(value),"json":json_stringify(value)}),
                expected,
                "{value}"
            );
        }
    }
}
