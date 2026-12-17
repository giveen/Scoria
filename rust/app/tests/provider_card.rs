use scoria::provider_card;
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let path = std::env::temp_dir().join(format!(
        "scoria-provider-card-{}.json",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&path, serde_json::to_vec(cases).unwrap()).unwrap();
    let out = Command::new("node")
        .arg("tests/support/provider_card.cjs")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn original_card_fields_links_branding_and_presets() {
    let cases = provider_card::IDS.map(|provider| json!({"provider":provider}));
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let id = case["provider"].as_str().unwrap();
        assert!(provider_card::supported(id));
        let spec = provider_card::spec(id).unwrap();
        let key = want["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|input| input["data-provider"] == id)
            .unwrap();
        assert_eq!(key["placeholder"], spec["placeholder"]);
        assert_eq!(
            key["type"],
            if spec["secret"] == true {
                "password"
            } else {
                "text"
            }
        );
        let fields = want["inputs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|input| input["data-hand"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            fields.iter().any(|name| name.ends_with(".models")),
            !spec["models"].is_null()
        );
        assert_eq!(
            fields.iter().any(|name| name.ends_with(".context")),
            spec["context"] == true
        );
        assert_eq!(
            want["links"].as_array().unwrap().first(),
            spec["link"].as_object().map(|_| &spec["link"])
        );
        if id == "local" {
            assert_eq!(want["presets"], json!(provider_card::PRESETS));
        } else {
            assert_eq!(
                want["service"]
                    .get("name")
                    .or_else(|| want["service"].get("label"))
                    .unwrap(),
                &spec["name"]
            );
        }
    }
    assert!(!provider_card::supported("copilot"));
    assert!(provider_card::spec("copilot").is_none());
}
#[test]
fn provider_specific_errors_match_original_explain() {
    let mut cases = Vec::new();
    for provider in provider_card::IDS {
        for status in [0, 400, 401, 402, 403, 404, 429, 500] {
            for code in ["", "network", " CREDIT_BALANCE_EXHAUSTED "] {
                for keyless in [false, true] {
                    cases.push(json!({"kind":"error","provider":provider,"status":status,"code":code,"message":"owned error","keyless":keyless}));
                }
            }
        }
    }
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let actual = provider_card::error_key(
            case["provider"].as_str().unwrap(),
            case["status"].as_u64().unwrap() as u16,
            case["code"].as_str().unwrap(),
            case["keyless"] == true,
        );
        assert_eq!(actual, want["key"].as_str(), "{case}");
    }
}
#[test]
fn edits_and_late_probe_results_cannot_accept_an_old_credential() {
    let mut state = provider_card::Probe::default();
    state.edit(true);
    let old = state.revision;
    state.edit(true);
    let current = state.revision;
    assert!(!state.finish(old, Err("stale rejected key".into())));
    assert!(state.finish(current, Ok(())));
    assert!(state.accepted && !state.checking && state.status.is_empty());
    state.unsaved = true;
    state.edit(false);
    assert!(!state.accepted && !state.checking && state.unsaved);
    assert!(!state.finish(current, Ok(())));
    assert!(provider_card::has("custom", "", "http://owned"));
    assert!(!provider_card::has("anthropic", "", "http://owned"));
    assert!(!provider_card::served_fallback(
        "custom",
        &["owned".into()],
        401
    ));
    assert!(!provider_card::served_fallback(
        "local",
        &["owned".into()],
        403
    ));
    assert!(provider_card::served_fallback(
        "custom",
        &["owned".into()],
        404
    ));
    assert!(!provider_card::served_fallback(
        "anthropic",
        &["owned".into()],
        404
    ));
}
#[test]
fn source_deepseek_status_words_and_served_window_warnings() {
    let mut cases = Vec::new();
    for status in [400, 401, 402, 403, 429, 500, 503] {
        for code in ["", "network"] {
            cases.push(json!({"kind":"deepseekError","status":status,"code":code}));
        }
    }
    for raw in [
        "", "bad", "-32", "65536", "106999.4", "107,000", "131_072", "0",
    ] {
        cases.push(json!({"kind":"contextWarning","raw":raw}));
    }
    for provider in ["custom", "local", "deepseek"] {
        cases.push(json!({"kind":"cramped","provider":provider,"models":[{"name":"One","context":65536},{"name":"Two","context":0},{"name":"Three","context":106999},{"name":"Hidden fourth","context":128},{"name":"Enough","context":131072}]}));
    }
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let actual = match case["kind"].as_str().unwrap() {
            "deepseekError" => provider_card::card_error_key(
                "deepseek",
                case["status"].as_u64().unwrap() as u16,
                case["code"].as_str().unwrap(),
                false,
            )
            .map(|key| json!({"key":key}))
            .unwrap_or(json!({"message":"owned error"})),
            "contextWarning" => json!(provider_card::context_warning(
                case["raw"].as_str().unwrap()
            )),
            "cramped" => {
                if matches!(case["provider"].as_str().unwrap(), "local" | "custom") {
                    provider_card::cramped(case["models"].as_array().unwrap()).map(|models|json!({"key":"settings.window.small","models":models,"need":"107,000"})).unwrap_or(Value::Null)
                } else {
                    Value::Null
                }
            }
            _ => unreachable!(),
        };
        assert_eq!(actual, want, "{case}");
    }
}
#[test]
fn legacy_manual_native_profiles_keep_explicit_names_and_advertised_safety() {
    let old = vec![
        json!({"id":"custom:owned","api":"owned","provider":"custom","context":65536,"opaque":{"keep":true}}),
    ];
    let rows = provider_card::retain_legacy_models(
        "custom",
        &["owned".into(), "unlisted".into()],
        &old,
        Vec::new(),
    );
    assert_eq!(rows[0], old[0]);
    assert!(!scoria::model_catalog::window_offered(&rows[0]));
    assert_eq!(rows[1]["nativeLegacyManual"], true);
    assert_eq!(rows[1]["context"], 0);
    let fresh = vec![json!({"id":"owned","api":"owned","context":262144})];
    assert_eq!(
        provider_card::retain_legacy_models("custom", &["owned".into()], &old, fresh.clone()),
        fresh
    );
}
