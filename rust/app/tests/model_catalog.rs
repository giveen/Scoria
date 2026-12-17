use scoria::model_catalog::{self, MIN_CONTEXT};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::PathBuf, process::Command};
#[test]
fn native_manual_api_names_do_not_cross_missing_saved_providers() {
    let source = oracle(&[
        json!({"kind":"collect","catalog":[{"id":"custom:edit-fixture","api":"edit-fixture","provider":"custom","context":0}],"address":"http://owned","requested":"edit-fixture","preferred":"edit-fixture"}),
    ]);
    assert_eq!(source[0]["resolved"], "custom:edit-fixture");
    let legacy = vec![
        json!({"id":"custom:edit-fixture","api":"edit-fixture","provider":"custom","nativeLegacyManual":true}),
    ];
    assert!(
        model_catalog::resolve_saved(
            &legacy,
            "edit-fixture",
            "edit-fixture",
            Some("not-registered")
        )
        .is_none()
    );
    assert!(model_catalog::resolve_saved(&legacy, "", "edit-fixture", Some("custom")).is_none());
    assert_eq!(
        model_catalog::resolve_saved(&legacy, "edit-fixture", "", Some("custom")),
        legacy.first()
    );
    let mut manual = legacy.clone();
    manual[0]
        .as_object_mut()
        .unwrap()
        .remove("nativeLegacyManual");
    manual[0]["nativeManualModel"] = json!(true);
    assert!(
        model_catalog::resolve_saved(&manual, "edit-fixture", "", Some("not-registered")).is_none()
    );
    // Imported source catalogue IDs/API aliases remain authoritative when a
    // stale native provider field survives an older import.
    let catalogue =
        vec![json!({"id":"custom:edit-fixture","api":"edit-fixture","provider":"custom"})];
    assert_eq!(
        model_catalog::resolve_saved(&catalogue, "edit-fixture", "", Some("not-registered")),
        catalogue.first()
    );
    assert_eq!(
        model_catalog::resolve_saved(
            &catalogue,
            "custom:edit-fixture",
            "",
            Some("not-registered")
        ),
        catalogue.first()
    );
}
#[test]
fn missing_canonical_choices_follow_original_fallback_order() {
    let catalog = json!([
        {"id":"custom:available","api":"available","provider":"custom","context":131072},
        {"id":"deepseek:preferred","api":"preferred","provider":"deepseek","context":131072}
    ]);
    let mut cases = ["", "custom:available", "deepseek:preferred"]
        .map(|preferred|json!({"kind":"collect","catalog":catalog,"address":"http://owned","keys":{"deepseek":"owned-key"},"requested":"local:removed","preferred":preferred})).to_vec();
    cases.push(json!({"kind":"collect","catalog":[catalog[0].clone()],"address":"http://owned","requested":"local:removed"}));
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let models: Vec<Value> = serde_json::from_value(want["models"].clone()).unwrap();
        let actual = model_catalog::resolve_saved(
            &models,
            "local:removed",
            case["preferred"].as_str().unwrap_or(""),
            Some("local"),
        )
        .unwrap();
        assert_eq!(actual["id"], want["resolved"]);
        // The persisted effective choice remains usable on the second turn.
        assert_eq!(
            model_catalog::resolve_saved(
                &models,
                actual["id"].as_str().unwrap(),
                "local:removed",
                actual["provider"].as_str()
            ),
            Some(actual)
        );
    }
}
fn oracle(cases: &[Value]) -> Vec<Value> {
    oracle_locale(cases, "en-US")
}
fn oracle_locale(cases: &[Value], locale: &str) -> Vec<Value> {
    let file = std::env::temp_dir().join(format!(
        "scoria-model-catalog-{}.json",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&file, serde_json::to_vec(cases).unwrap()).unwrap();
    let out = Command::new("node")
        .env("LC_ALL", format!("{}.UTF-8", locale.replace('-', "_")))
        .arg("tests/support/model_catalog.cjs")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
fn connected(case: &Value, provider: &str) -> bool {
    let keys = case["keys"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, value)| match value {
            Value::Null => false,
            Value::Bool(v) => *v,
            Value::String(v) => !v.is_empty(),
            Value::Number(v) => v.as_f64() != Some(0.),
            _ => true,
        })
        .map(|(key, _)| key.clone())
        .collect::<BTreeSet<_>>();
    model_catalog::connected(
        provider,
        &keys,
        case["account"] == true,
        case["copilot"] == true,
        case["antigravity"] == true,
        case["address"].as_str().is_some_and(|v| !v.is_empty()),
    )
}
#[test]
fn collection_minimum_window_credential_scope_and_legacy_resolution_match_source() {
    let catalog = json!([{"id":"openai:shared","api":"shared","provider":"openai","context":128000,"nativeUnknown":"keep"},{"id":"deepseek:shared","api":"shared","provider":"deepseek","context":128000},{"id":"custom:small","api":"small","provider":"custom","context":65536},{"id":"local:edge","api":"edge","provider":"local","context":MIN_CONTEXT},{"id":"anthropic:untold","api":"untold","provider":"anthropic"},{"id":"chatgpt:gpt","api":"gpt","provider":"chatgpt","context":1000000},{"id":"copilot:cp","api":"cp","provider":"copilot","context":128000},{"id":"antigravity:ag","api":"ag","provider":"antigravity","context":128000}]);
    let mut cases = Vec::new();
    for keys in [
        json!({}),
        json!({"openai":"key"}),
        json!({"deepseek":"key","openai":"key","local":"address","anthropic":"key"}),
        json!({"copilot":"pat"}),
    ] {
        for requested in ["", "shared", "openai:shared", "custom:small", "missing"] {
            for preferred in ["", "openai:shared", "deepseek:shared"] {
                cases.push(json!({"kind":"collect","catalog":catalog,"keys":keys,"address":"http://owned","requested":requested,"preferred":preferred}));
            }
        }
    }
    for context in [
        Value::Null,
        json!(0),
        json!(-1),
        json!(MIN_CONTEXT - 1),
        json!(MIN_CONTEXT),
        json!(128000),
        json!("106999"),
        json!("107000"),
        json!("0xff"),
        json!(true),
        json!([]),
        json!("bad"),
    ] {
        cases.push(json!({"kind":"collect","keys":{"openai":"key"},"catalog":[{"id":"openai:x","api":"x","provider":"openai","context":context}]}));
    }
    for account in [false, true] {
        for copilot in [false, true] {
            for antigravity in [false, true] {
                cases.push(json!({"kind":"connected","keys":{"openai":"key","copilot":""},"account":account,"copilot":copilot,"antigravity":antigravity,"address":"http://owned","providers":model_catalog::ORDER}));
            }
        }
    }
    let expected = oracle(&cases);
    for (index, (case, want)) in cases.iter().zip(expected).enumerate() {
        let actual = if case["kind"] == "connected" {
            json!(model_catalog::ORDER.map(|provider| connected(case, provider)))
        } else {
            let models = model_catalog::collect(case["catalog"].as_array().unwrap(), |provider| {
                connected(case, provider)
            });
            json!({"resolved":model_catalog::id(&models,case["requested"].as_str().unwrap_or(""),case["preferred"].as_str().unwrap_or("")),"models":models})
        };
        assert_eq!(actual, want, "source case {index}: {case}");
    }
    assert!(cases.len() > 75);
}
#[test]
fn source_stage_company_threshold_provider_order_and_window_labels_match() {
    let mut cases = Vec::new();
    for count in [1, 12, 13, 24] {
        for missing in [false, true] {
            let mut models=(0..count).map(|index|json!({"id":format!("opencode:m{index}"),"provider":"opencode","api":format!("m{index}"),"name":format!("Model {index}"),"context":128000,"group":if index%3==0{"Maker 10"}else if index%3==1{"Maker 2"}else{"éclair"}})).collect::<Vec<_>>();
            if missing {
                models[0].as_object_mut().unwrap().remove("group");
            }
            models.push(json!({"id":"deepseek:chosen","provider":"deepseek","api":"chosen","context":128000}));
            cases.push(json!({"kind":"groups","catalog":models,"keys":{"opencode":"key","deepseek":"key"},"chosen":"opencode:m2"}));
        }
    }
    for tokens in [
        32768, 128000, 272000, 949999, 950000, 1000000, 1050000, 1060000, 1280000,
    ] {
        cases.push(json!({"kind":"size","tokens":tokens}));
    }
    let expected = oracle(&cases);
    for (case, want) in cases.iter().zip(expected) {
        let actual = if case["kind"] == "size" {
            json!(model_catalog::size(case["tokens"].as_f64().unwrap()))
        } else {
            let models = model_catalog::collect(case["catalog"].as_array().unwrap(), |provider| {
                connected(case, provider)
            });
            model_catalog::groups(&models, case["chosen"].as_str().unwrap(), "en-US").unwrap()
        };
        assert_eq!(actual, want, "{case}");
    }
}

#[test]
fn actual_source_natural_company_order_matches_locale_base_collation() {
    let names = [
        "Maker 10",
        "Maker 2",
        "maker 02",
        "éclair",
        "Eclair",
        "Ångström",
        "Zebra",
        "äther",
        "Örebro",
        "Istanbul",
        "ıstanbul",
        "İstanbul",
        "Straße",
        "Strasse",
        "甲",
        "乙",
        "Maker ٢",
        "Maker 12",
        "A-B",
        "A B",
        "A_B",
    ];
    for locale in ["en-US", "de-DE", "sv-SE", "tr-TR", "zh-CN"] {
        let expected = oracle_locale(&[json!({"kind":"sort","names":names})], locale);
        let actual = model_catalog::sort_names(names.map(str::to_owned).to_vec(), locale).unwrap();
        assert_eq!(json!(actual), expected[0], "source locale {locale}");
    }
}

#[test]
fn source_switch_history_and_summary_provider_follow_window_sizes() {
    let mut cases = Vec::new();
    for context in [
        json!(107000),
        json!(128000),
        json!(1000000),
        json!(0),
        Value::Null,
    ] {
        for messages in [
            json!([]),
            json!([{"role":"user"}]),
            json!([{"role":"user"},{"role":"compact"}]),
            json!([{"role":"assistant"},{"role":"compact","slot":"s1"}]),
            json!([{"role":"compact"},{"role":"multi"}]),
        ] {
            cases.push(json!({"kind":"switch","keys":{"openai":"key","deepseek":"key"},"catalog":[{"id":"deepseek:old","provider":"deepseek","context":128000},{"id":"openai:new","provider":"openai","context":context}],"current":"deepseek:old","next":"openai:new","messages":messages}));
        }
    }
    let expected = oracle(&cases);
    for (case, want) in cases.iter().zip(expected) {
        let models = model_catalog::collect(case["catalog"].as_array().unwrap(), |provider| {
            connected(case, provider)
        });
        assert_eq!(
            json!({"history":model_catalog::has_history(case["messages"].as_array().unwrap()),"summarizer":model_catalog::summarizer(&models,case["current"].as_str().unwrap(),case["next"].as_str().unwrap()),"window":model_catalog::window_of(&models,case["next"].as_str().unwrap())}),
            want,
            "{case}"
        );
    }
}

#[test]
fn original_manual_windows_cap_training_limits_and_do_not_accept_small_overrides() {
    let mut cases = Vec::new();
    for provider in ["local", "custom", "basalt"] {
        for context in [
            "", "32,768", "106999", "107_000", "131.072", "200000", "bad",
        ] {
            cases.push(json!({"kind":"hand","provider":provider,"names":" first , second,first, , third ","context":context,"basalt":150000,"catalog":[{"id":format!("{provider}:first"),"api":"first","provider":provider,"context":128000,"limit":128000,"nativeUnknown":"keep"},{"id":format!("{provider}:limited"),"api":"limited","provider":provider,"context":0,"limit":65536}]}));
        }
    }
    let expected = oracle(&cases);
    for (case, want) in cases.iter().zip(expected) {
        let hand = model_catalog::hand(
            case["names"].as_str().unwrap(),
            case["context"].as_str().unwrap(),
        );
        let actual = model_catalog::by_hand(
            case["provider"].as_str().unwrap(),
            case["catalog"].as_array().unwrap(),
            &hand,
            case["basalt"].as_u64().unwrap(),
        );
        let mut source_hand = hand;
        source_hand["address"] = json!("");
        assert_eq!(json!({"hand":source_hand,"models":actual}), want, "{case}");
    }
}
