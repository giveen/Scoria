use scoria::antigravity_card as card;
mod store {
    pub use scoria::store::*;
}
use serde_json::{Value, json};
#[test]
fn actual_source_account_transitions_and_card_actions() {
    let mut cases = vec![json!({"kind":"spec"})];
    for info in [
        Value::Null,
        json!({"code":"antigravity_cli_missing"}),
        json!({"code":"antigravity_not_logged_in","message":"ignored"}),
        json!({"message":"owned failure"}),
        json!({"connected":true,"tier":{"name":"Owned"}}),
        json!({"connected":true}),
    ] {
        cases.push(json!({"kind":"problem","info":info}));
        for was in [false, true] {
            for enabled in [false, true] {
                for show in [false, true] {
                    for empty in [false, true] {
                        cases.push(json!({"kind":"apply","info":info,"was":was,"enabled":enabled,"showError":show,"models":if empty{json!([])}else{json!([{}])}}));
                    }
                }
            }
        }
    }
    for connected in [false, true] {
        for waiting in [false, true] {
            for name in [
                Value::Null,
                json!("Owned"),
                json!(""),
                json!(2),
                json!([]),
                json!({}),
            ] {
                cases.push(json!({"kind":"paint","account":{"connected":connected,"waiting":waiting,"tier":{"name":name}}}));
            }
        }
    }
    let file = std::env::temp_dir().join(format!("scoria-agy-card-{}.json", uuid::Uuid::new_v4()));
    std::fs::write(&file, serde_json::to_vec(&cases).unwrap()).unwrap();
    let output = std::process::Command::new("node")
        .arg("tests/support/antigravity_card.cjs")
        .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, want) in cases.iter().zip(expected) {
        let got = match case["kind"].as_str().unwrap() {
            "spec" => {
                json!({"links":[card::CLI_URL],"actions":["login","logout","apikey"],"masked":true})
            }
            "problem" => card::problem(&case["info"]),
            "paint" => card::presentation(&case["account"]),
            _ => card::apply(
                &case["info"],
                case["was"] == true,
                case["enabled"] == true,
                case["showError"] == true,
                case["models"].as_array().unwrap().is_empty(),
            ),
        };
        assert_eq!(got, want, "{case}");
    }
}
#[test]
fn enabled_storage_preserves_unknown_settings_and_rejects_invalid_records() {
    let path = std::env::temp_dir().join(format!("scoria-agy-enabled-{}", uuid::Uuid::new_v4()));
    let store = store::Store::new(path.clone());
    assert!(card::load_enabled(&store, true).unwrap());
    store
        .write("native-antigravity", &json!({"future":17}))
        .unwrap();
    card::save_enabled(&store, true).unwrap();
    assert_eq!(
        store.read("native-antigravity").unwrap().unwrap(),
        json!({"future":17,"enabled":true})
    );
    store
        .write("native-antigravity", &json!(["opaque"]))
        .unwrap();
    assert!(card::save_enabled(&store, false).is_err());
    assert!(card::load_enabled(&store, false).is_err());
    assert_eq!(
        store.read("native-antigravity").unwrap().unwrap(),
        json!(["opaque"])
    );
    assert_eq!(
        card::presentation(&json!({"connected":true,"tier":{"name":"Owned"}}))["who"]["suffix"],
        " · Owned"
    );
    std::fs::remove_dir_all(path).unwrap();
}
