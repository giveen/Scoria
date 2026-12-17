use scoria::about::{ENGINE, Info, LINKS};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn original_about_diagnostics_and_links_preserve_platform_and_optional_sections() {
    let systems = [
        ("win32", "10.0.21999"),
        ("win32", "10.0.22000"),
        ("win32", "10.0.26100"),
        ("win32", "6.1.7601"),
        ("win32", "010.0.022000"),
        ("win32", ""),
        ("win32", "unknown"),
        ("darwin", "15.2.0"),
        ("linux", "6.14.0"),
        ("freebsd", "14.1"),
    ];
    let statuses = [
        (Value::Null, json!([])),
        (json!({"state":"stopped"}), json!([])),
        (
            json!({"state":"running","address":"http://127.0.0.1:8080","apiKey":"NEVER_COPY","logs":["PRIVATE"]}),
            json!([{"status":"connected"},{"status":"disconnected"}]),
        ),
        (
            json!({"state":"","address":"unused"}),
            json!([null, {"status":"connected"}]),
        ),
        (
            json!({"state":true,"address":42}),
            json!([{"status":"connected"}]),
        ),
    ];
    let cases: Vec<_> = systems.iter().flat_map(|(platform, system)| statuses.iter().map(move |(basalt, servers)| json!({"info":{"version":"1.6.2","platform":platform,"arch":"x64","system":system},"language":"uk","basalt":basalt,"servers":servers}))).collect();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/about.cjs"))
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
    let result = child.wait_with_output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let expected: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(serde_json::to_value(LINKS).unwrap(), expected["links"]);
    for (case, expected) in cases.iter().zip(expected["cases"].as_array().unwrap()) {
        let info: Info = serde_json::from_value(case["info"].clone()).unwrap();
        assert_eq!(info.system_name(), expected["name"], "{case}");
        // A native port truthfully reports GPUI rather than fictitious Electron/Chromium versions.
        let expected = expected["details"]
            .as_str()
            .unwrap()
            .replace("Electron fixture-e, Chromium fixture-c", ENGINE);
        let actual = info.details(
            case["language"].as_str().unwrap(),
            Some(&case["basalt"]),
            case["servers"].as_array().unwrap(),
        );
        assert_eq!(actual, expected, "{case}");
        assert!(!actual.contains("NEVER_COPY") && !actual.contains("PRIVATE"));
    }
}
