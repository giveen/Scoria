use scoria::copilot_card;
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let file =
        std::env::temp_dir().join(format!("scoria-copilot-card-{}.json", uuid::Uuid::new_v4()));
    std::fs::write(&file, serde_json::to_vec(cases).unwrap()).unwrap();
    let output = Command::new("node")
        .arg("tests/support/copilot_card.cjs")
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
fn source_account_status_badges_pat_routes_and_exact_links() {
    let mut cases = vec![json!({"kind":"spec"})];
    for info in [
        json!(null),
        json!({"code":"copilot_cli_missing"}),
        json!({"code":"copilot_not_logged_in","message":"ignored"}),
        json!({"message":"owned failure"}),
        json!({"connected":true,"login":"owned-user"}),
        json!({"connected":true,"login":""}),
    ] {
        cases.push(json!({"kind":"problem","info":info}));
        for was in [false, true] {
            for enabled in [false, true] {
                for show_error in [false, true] {
                    for models in [json!([]), json!([{"api":"owned"}])] {
                        cases.push(json!({"kind":"apply","was":was,"info":info,"enabled":enabled,"showError":show_error,"models":models}));
                    }
                }
            }
        }
    }
    for connected in [false, true] {
        for waiting in [false, true] {
            for has_token in [false, true] {
                for accepted in [false, true] {
                    for login in ["", "owned-user"] {
                        for models in [json!([]), json!([{"api":"a"},{"api":"a"},{"api":"b"}])] {
                            cases.push(json!({"kind":"paint","account":{"connected":connected,"waiting":waiting,"login":login},"hasToken":has_token,"accepted":accepted,"models":models}));
                        }
                    }
                }
            }
        }
    }
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let got = match case["kind"].as_str().unwrap() {
            "spec" => {
                json!({"links":[copilot_card::CLI_URL,copilot_card::TOKEN_URL],"placeholder":copilot_card::PLACEHOLDER,"actions":["login","logout"]})
            }
            "problem" => copilot_card::problem(&case["info"]),
            "apply" => copilot_card::apply(
                &case["info"],
                case["was"] == true,
                case["enabled"] == true,
                case["showError"] == true,
                case["models"].as_array().unwrap().is_empty(),
            ),
            _ => copilot_card::presentation(
                &case["account"],
                case["hasToken"] == true,
                case["accepted"] == true,
                case["models"].as_array().unwrap(),
            ),
        };
        assert_eq!(got, want, "{case}");
    }
}
#[test]
fn enabled_preferences_preserve_opaque_data_and_malformed_files() {
    let root = std::env::temp_dir().join(format!(
        "scoria-copilot-card-store-{}",
        uuid::Uuid::new_v4()
    ));
    let store = scoria::store::Store::new(root.clone());
    assert!(!copilot_card::load_enabled(&store, false).unwrap());
    assert!(copilot_card::load_enabled(&store, true).unwrap());
    store
        .write(
            "native-copilot",
            &json!({"opaque":{"keep":true},"enabled":true}),
        )
        .unwrap();
    copilot_card::save_enabled(&store, false).unwrap();
    assert_eq!(
        store.read("native-copilot").unwrap().unwrap(),
        json!({"opaque":{"keep":true},"enabled":false})
    );
    assert!(!copilot_card::load_enabled(&store, true).unwrap());
    store.write("native-copilot", &json!([])).unwrap();
    let before = std::fs::read(root.join("native-copilot.json")).unwrap();
    assert!(copilot_card::load_enabled(&store, false).is_err());
    assert!(copilot_card::save_enabled(&store, true).is_err());
    assert_eq!(
        before,
        std::fs::read(root.join("native-copilot.json")).unwrap()
    );
    std::fs::remove_dir_all(root).unwrap();
}
#[test]
fn model_rejections_preserve_original_provider_error_words() {
    let mut cases = Vec::new();
    for status in [0, 401, 402, 429, 500] {
        for code in [
            "",
            "invalid_token",
            "copilot_cli_missing",
            "copilot_not_logged_in",
            " NETWORK ",
        ] {
            for message in ["", "owned fixture error"] {
                cases.push(json!({"kind":"modelError","info":{"status":status,"code":code,"message":message}}));
            }
        }
    }
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let info = &case["info"];
        assert_eq!(
            copilot_card::model_problem(
                info["status"].as_u64().unwrap() as u16,
                info["code"].as_str().unwrap(),
                info["message"].as_str().unwrap()
            ),
            want,
            "{case}"
        );
    }
}
