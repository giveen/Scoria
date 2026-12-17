//! Compare legacy (non-u) JavaScript regex behavior through the actual Rules API.
use scoria::rules::Matcher;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
    sync::atomic::AtomicBool,
};

#[test]
fn source_legacy_regex_case_classes_backreferences_and_escapes_match() {
    let patterns = [
        "s",
        "k",
        "i",
        "σ",
        "é",
        "ß",
        "ẞ",
        "ᾀ",
        "ᾈ",
        "[a-z]",
        "[ſ]",
        "[^a-z]",
        r"\w",
        r"\W",
        r"\bſ\b",
        r"(s)\1",
        r"(?<a>s)\k<a>",
        r"(?<\u{61}>s)\k<a>",
        r"(?<=s)ſ",
        r"^\u{2}$",
        r"\u{41}",
        r"[\u{41}]",
        r"\u{1F600}",
        r"\u{bad}",
        r"\u{",
        r"\u{0}",
        r"\u{01}",
        r"\\u{2}",
        r"\u{110000}",
        r"\u{FFFFFFFFFFFFFFFF}",
    ];
    let inputs = [
        "s",
        "S",
        "ſ",
        "k",
        "K",
        "K",
        "i",
        "I",
        "ı",
        "İ",
        "σ",
        "ς",
        "Σ",
        "é",
        "É",
        "ß",
        "ẞ",
        "ᾀ",
        "ᾈ",
        "sſ",
        "ss",
        "SS",
        "ſſ",
        "sS",
        "uu",
        "A",
        "u{bad}",
        "u{",
        "😀",
        "\0",
        "",
        "u{110000}",
    ];
    let mut cases = Vec::new();
    // Exercise every cased BMP scalar through Source's real legacy RegExp API,
    // including full-uppercase expansions and characters whose simple mapping
    // differs from JavaScript Canonicalize.
    for cp in 0..=0xffff {
        let Some(ch) = char::from_u32(cp) else {
            continue;
        };
        let literal = ch.to_string();
        let upper: String = ch.to_uppercase().collect();
        let lower: String = ch.to_lowercase().collect();
        if upper == literal && lower == literal {
            continue;
        }
        let mut inputs = vec![literal, upper, lower];
        inputs.sort();
        inputs.dedup();
        for input in inputs {
            cases.push(json!({"op":"holds","condition":{"field":"command","op":"regex","value":format!(r"^\u{cp:04X}$")},"facts":{"command":input}}));
        }
    }
    for pattern in patterns {
        for input in inputs.iter().map(|s| s.to_string()).chain(["u".repeat(41)]) {
            cases.push(json!({"op":"holds","condition":{"field":"command","op":"regex","value":pattern},"facts":{"command":input}}));
            cases.push(json!({"op":"matches","matcher":pattern,"values":[input]}));
        }
    }
    for pattern in ["source*", "*k*", "*ſ*", "*ı*", "*σ*", "*ᾀ*"] {
        for input in [
            "source.rs",
            "ſource.rs",
            "SOURCE.rs",
            "k",
            "K",
            "s",
            "ſ",
            "I",
            "ı",
            "σ",
            "ς",
            "Σ",
            "ᾀ",
            "ᾈ",
        ] {
            cases.push(json!({"op":"holds","condition":{"field":"command","op":"matches","value":pattern},"facts":{"command":input}}));
            cases.push(json!({"op":"permitted","rule":format!("Bash({pattern})"),"facts":{"tool_name":"Bash","command":input}}));
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules_matching.cjs"))
        .arg(&root)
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
    eprintln!("Comparing {} actual Source legacy-regex cases", cases.len());
    let cancel = AtomicBool::new(false);
    let mut matcher = Matcher::new(&cancel);
    let mut differences = vec![];
    for (case, expected) in cases.iter().zip(expected) {
        let actual = match case["op"].as_str().unwrap() {
            "holds" => matcher.holds(&case["condition"], &case["facts"]).unwrap(),
            "matches" => matcher
                .matches(&case["matcher"], case["values"].as_array().unwrap())
                .unwrap(),
            "permitted" => matcher.permitted(&case["rule"], &case["facts"]).unwrap(),
            _ => unreachable!(),
        };
        if Value::Bool(actual) != expected {
            differences.push(json!({"case":case,"expected":expected,"actual":actual}));
        }
    }
    assert!(
        differences.is_empty(),
        "{} of {} actual Source cases differ; first cases: {}",
        differences.len(),
        cases.len(),
        serde_json::to_string(&differences[..differences.len().min(12)]).unwrap()
    );
}
