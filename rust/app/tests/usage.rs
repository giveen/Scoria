use chrono::NaiveDate;
use scoria::{
    store::Store,
    usage::{Ledger, Total, Usage, parts},
};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf, process::Command, sync::Arc};
struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-usage-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn tool_steps_are_counted_once_and_survive_a_later_provider_error() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::atomic::AtomicBool,
        time::Duration,
    };
    let profile = Profile::new();
    let usage = Usage(Store::new(profile.0.join("store")));
    let workspace = profile.0.join("workspace");
    fs::create_dir(&workspace).unwrap();
    fs::write(workspace.join("readme.txt"), "Owned usage fixture").unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let peer = std::thread::spawn(move || {
        for index in 0..2 {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(socket.try_clone().unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some(size) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = size.trim().parse::<usize>().unwrap();
                }
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let (status, body) = if index == 0 {
                (
                    "200 OK",
                    json!({"choices":[{"message":{"role":"assistant","content":"","tool_calls":[{"id":"read-1","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"readme.txt\"}"}}]},"finish_reason":"tool_calls"}],"usage":{"prompt_tokens":20,"completion_tokens":5,"cached_tokens":3}}),
                )
            } else {
                (
                    "400 Bad Request",
                    json!({"error":{"message":"Owned second-step refusal"}}),
                )
            };
            let body = body.to_string();
            write!(socket,"HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let config = scoria::providers::ProviderConfig {
        id: "custom".into(),
        name: "Owned peer".into(),
        base_url: address,
        model: "tool-model".into(),
        ..Default::default()
    };
    let context = scoria::agent::AgentContext {
        project: false,
        plans: None,
        questions: None,
        quiet: false,
        rules: None,
        compaction: None,
        cwd: workspace,
        private_root: usage.0.root().to_path_buf(),
        permission_mode: scoria::permissions::ModeHandle::default(),
        permission_grants: None,
        mcp: BTreeMap::new(),
        skills: None,
        routines: None,
        helpers: None,
    };
    let options = scoria::providers::CompletionOptions {
        usage: Some(usage.clone()),
        usage_name: Some("Named tool model".into()),
        ..Default::default()
    };
    let result = scoria::agent::run_with_options(
        &config,
        &[json!({"role":"user","content":"Read the owned file"})],
        "",
        &context,
        &options,
        |_| {},
        &AtomicBool::new(false),
    );
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("Owned second-step refusal")
    );
    peer.join().unwrap();
    let ledger = usage.read().unwrap();
    let totals = ledger.totals(0, chrono::Local::now().date_naive());
    assert_eq!(totals["custom"].requests, 1.);
    assert_eq!(totals["custom"].tokens, 25.);
    assert_eq!(totals["custom"].cached, 3.);
    assert_eq!(ledger.name("custom|tool-model"), "Named tool model");
}
#[test]
fn ledger_parts_periods_models_and_daily_rows_match_actual_original_javascript() {
    let profile = Profile::new();
    let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
    let at = 1797422400000_i64;
    let examples = vec![
        Value::Null,
        json!({}),
        json!({"total_tokens":20}),
        json!({"prompt_tokens":10,"completion_tokens":3,"cached_tokens":30}),
        json!({"prompt_tokens":10,"cached_tokens":null,"prompt_cache_hit_tokens":7,"written_tokens":4}),
        json!({"prompt_tokens":12,"prompt_tokens_details":{"cached_tokens":2},"completion_tokens":8}),
        json!({"prompt_tokens":-3,"completion_tokens":2}),
    ];
    let records = json!([
        {"config":{"provider":"openai","model":"a","name":"Named A"},"usage":{"prompt_tokens":10,"completion_tokens":3,"cached_tokens":30}},
        {"config":{"provider":"openai","model":"a"},"usage":{"prompt_tokens":12,"completion_tokens":8,"written_tokens":3}},
        {"config":{"provider":"deepseek","model":"b"},"usage":{"prompt_tokens":20,"completion_tokens":5,"prompt_cache_hit_tokens":7}},
        {"config":{"provider":"not-a-provider","model":"skip"},"usage":{"prompt_tokens":90}},
        {"config":{"provider":"custom","model":""},"usage":{"prompt_tokens":90}},
        {"config":{"provider":"local","model":"zero"},"usage":null}
    ]);
    let saved = json!({"version":1,"since":17,"days":{
        "2026-11-16":{"openai|a":[2,1,0,3,1]},
        "2026-11-17":{"anthropic|c":[7,0,2,4,2]},
        "2026-12-09":{"local|d":[5,0,0,5,1]},
        "2026-12-10":{"local|d":[3,0,0,2,1]},
        "2026-12-15":{"deepseek|b":[9,2,0,1,1]},
        "2026-12-17":{"custom|future":[1,0,0,2,1]}
    },"names":{"anthropic|c":"Named C"},"rates":{"openai":{"tokens":{"left":33}}},"unknown":"preserve"});
    let cases = json!([{"at":at,"saved":saved,"records":records,"parts":examples,"names":["openai|a","anthropic|c","local|d"]}]);
    let input = profile.0.join("cases.json");
    fs::write(&input, serde_json::to_vec(&cases).unwrap()).unwrap();
    let output = Command::new("node")
        .env("TZ", "UTC")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/support/usage_reference.cjs"))
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let original = &original[0];
    let usage = Usage(Store::new(profile.0.join("store")));
    usage.0.write("usage", &saved).unwrap();
    for record in records.as_array().unwrap() {
        let c = &record["config"];
        usage
            .record_at(
                c["provider"].as_str().unwrap(),
                c["model"].as_str().unwrap(),
                c["name"].as_str().unwrap_or(""),
                &record["usage"],
                today,
                at,
            )
            .unwrap();
    }
    let ledger = usage.read().unwrap();
    let expected = Ledger::from_value(original["data"].clone()).unwrap();
    assert_eq!(ledger.days, expected.days);
    assert_eq!(ledger.data["names"], expected.data["names"]);
    assert_eq!(ledger.data["rates"], saved["rates"]);
    assert_eq!(ledger.data["since"], 17);
    assert_eq!(ledger.data["unknown"], "preserve");
    for (at, days) in [0, 1, 7, 30].into_iter().enumerate() {
        let wanted: BTreeMap<String, Total> =
            serde_json::from_value(original["totals"][at].clone()).unwrap();
        assert_eq!(ledger.totals(days, today), wanted);
    }
    for (index, value) in examples.iter().enumerate() {
        let native = parts(value)
            .unwrap()
            .map(|p| json!({"input":p[0],"cached":p[1],"written":p[2],"output":p[3]}));
        let expected = &original["parts"][index];
        if let Some(native) = native {
            for key in ["input", "cached", "written", "output"] {
                assert_eq!(native[key].as_f64(), expected[key].as_f64());
            }
        } else {
            assert!(expected.is_null());
        }
    }
    for ((day, providers), expected) in ledger
        .daily(30, today)
        .iter()
        .zip(original["daily"].as_array().unwrap())
    {
        assert_eq!(day.to_string(), expected["day"]);
        let wanted: BTreeMap<String, f64> =
            serde_json::from_value(expected["providers"].clone()).unwrap();
        assert_eq!(providers, &wanted);
    }
    assert_eq!(
        serde_json::to_value(ledger.months()).unwrap(),
        original["months"]
    );
    assert_eq!(
        json!(["openai|a", "anthropic|c", "local|d"].map(|id| ledger.name(id))),
        original["names"]
    );
}
#[test]
fn concurrent_window_deltas_merge_without_overwriting_counts_and_corrupt_ledgers_are_preserved() {
    let profile = Profile::new();
    let usage = Arc::new(Usage(Store::new(profile.0.clone())));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let usage = usage.clone();
            scope.spawn(move || {
                for _ in 0..25 {
                    usage
                        .record(
                            "custom",
                            "owned-model",
                            "Owned model",
                            &json!({"prompt_tokens":3,"completion_tokens":2}),
                        )
                        .unwrap();
                }
            });
        }
    });
    let ledger = usage.read().unwrap();
    let totals = ledger.totals(0, chrono::Local::now().date_naive());
    assert_eq!(totals["custom"].requests, 200.);
    assert_eq!(totals["custom"].tokens, 1000.);
    let malformed =
        json!({"version":1,"days":{"2026-12-16":{"custom|x":[1,"bad",0,2,1]}},"names":{}});
    usage.0.write("usage", &malformed).unwrap();
    assert!(
        usage
            .record("custom", "x", "", &json!({"prompt_tokens":3}))
            .is_err()
    );
    assert_eq!(usage.0.read("usage").unwrap().unwrap(), malformed);
    assert!(parts(&json!({"prompt_tokens":"untrusted"})).is_err());
}
