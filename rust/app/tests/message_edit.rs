#[path = "../src/message_edit.rs"]
mod message_edit;
use message_edit::{Resend, question, resendable};
use serde_json::json;

#[test]
fn saved_prompt_reconstruction_matches_actual_original_methods() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new("node")
        .arg(root.join("rust/scripts/record-message-actions.cjs"))
        .arg(&root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reference: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    for case in reference["cases"].as_array().unwrap() {
        let entry = case["entry"].clone();
        assert_eq!(resendable(&entry), case["resendable"].as_bool().unwrap());
        if !resendable(&entry) {
            continue;
        }
        let resend = Resend::prepare(std::slice::from_ref(&entry), 0, None).unwrap();
        assert_eq!(resend.entry["text"], case["prompt"]["text"]);
        assert_eq!(resend.entry["at"], entry["at"]);
        for (native, source) in resend.entry["attachments"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .zip(case["prompt"]["attachments"].as_array().unwrap())
        {
            assert_eq!(native["name"], source["name"]);
            assert_eq!(native["payload"]["url"], source["ready"]["url"]);
        }
    }
    // Proven source-helper defect, kept visible rather than asserting false parity:
    // ordinary [user,assistant] never returns its expected regenerate toolbar markup.
    assert_eq!(reference["ordinaryRegenerateMarkup"], "");
    assert_eq!(reference["ordinaryAssistantIndex"], 1);
}

#[test]
fn regeneration_reuses_the_preceding_user_not_assistant_or_tool_text() {
    let mut messages = vec![
        json!({"role":"user","text":"Original question","at":123,"native":{"keep":"opaque"}}),
        json!({"role":"assistant","text":"thinking"}),
        json!({"role":"tool","content":"secret output"}),
        json!({"role":"assistant","content":"answer"}),
        json!({"role":"user","text":"later question"}),
    ];
    assert_eq!(question(&messages, 3), Some(0));
    let resend = Resend::prepare(&messages, question(&messages, 3).unwrap(), None).unwrap();
    resend.apply(&mut messages).unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["text"], "Original question");
    assert_eq!(messages[0]["at"], 123);
    assert_eq!(messages[0]["native"]["keep"], "opaque");
    assert_eq!(question(&messages, 0), None);
}

#[test]
fn edit_keeps_image_bytes_timestamp_and_metadata_without_reading_original_paths() {
    let mut messages = vec![
        json!({"role":"user","text":"Before","at":9,"attachments":[{"name":"photo.png","image":true,"path":"/must/not/be/read.png","custom":"keep"}],"content":[{"type":"text","text":"Before"},{"type":"image_url","image_url":{"url":"data:image/png;base64,SGk="}}],"native":{"signature":"keep"}}),
        json!({"role":"assistant","content":"old response"}),
    ];
    let before = messages.clone();
    let resend = Resend::prepare(&messages, 0, Some("Edited 火🦀")).unwrap();
    assert_eq!(messages, before, "planning must leave history untouched");
    resend.apply(&mut messages).unwrap();
    assert_eq!(messages[0]["content"][0]["text"], "Edited 火🦀");
    assert_eq!(messages[0]["content"][1], before[0]["content"][1]);
    assert_eq!(
        messages[0]["attachments"][0]["payload"]["url"],
        "data:image/png;base64,SGk="
    );
    for field in ["at", "native"] {
        assert_eq!(messages[0][field], before[0][field]);
    }
    assert_eq!(messages[0]["attachments"][0]["custom"], "keep");
}

#[test]
fn files_missing_or_remote_images_and_stale_snapshots_cannot_destroy_history() {
    for attachment in [
        json!({"name":"report.pdf","image":false}),
        json!({"name":"lost.png","image":true}),
        json!({"name":"remote.png","image":true,"url":"https://example.test/a.png"}),
    ] {
        let messages = vec![
            json!({"role":"user","text":"question","attachments":[attachment]}),
            json!({"role":"assistant","content":"answer"}),
        ];
        assert!(Resend::prepare(&messages, 0, None).is_err());
    }
    assert!(!resendable(&json!({"role":"assistant"})));
    assert!(!resendable(&json!({"role":"user","attachments":{}})));
    let mut messages = vec![
        json!({"role":"user","text":"before"}),
        json!({"role":"assistant","content":"answer"}),
    ];
    let resend = Resend::prepare(&messages, 0, Some("edited")).unwrap();
    messages[0]["text"] = json!("changed elsewhere");
    let before = messages.clone();
    assert!(resend.apply(&mut messages).is_err());
    assert_eq!(messages, before);
}

#[test]
fn blank_and_unchanged_edits_cancel_without_cutting_later_turns() {
    let messages = vec![
        json!({"role":"user","text":"Original"}),
        json!({"role":"assistant","content":"Later"}),
    ];
    for text in ["Original", "", " \n\t", "\u{feff}\u{3000}"] {
        assert!(Resend::edited(&messages, 0, text).unwrap().is_none());
    }
    assert!(
        Resend::edited(&messages, 0, "\u{85}").unwrap().is_some(),
        "JS trim does not discard NEL"
    );
    assert!(Resend::edited(&messages, 0, "Changed").unwrap().is_some());
    assert_eq!(messages.len(), 2);
}

#[test]
fn missing_api_credentials_are_rejected_before_a_resend_can_cut_history() {
    let messages = vec![
        json!({"role":"user","text":"Original"}),
        json!({"role":"assistant","content":"Original tail"}),
    ];
    let plan = Resend::prepare(&messages, 0, Some("Edited")).unwrap();
    for provider in [
        "openai",
        "anthropic",
        "gemini",
        "copilot",
        "owned-required-provider-fixture",
    ] {
        for key in [None, Some(""), Some("  ")] {
            let mut history = messages.clone();
            let result =
                message_edit::ensure_api_key(provider, "copilot-token", key.unwrap_or_default())
                    .and_then(|()| plan.apply(&mut history));
            assert!(result.is_err());
            assert_eq!(history, messages);
        }
    }
    for provider in ["basalt", "local", "custom", "chatgpt", "antigravity"] {
        assert!(message_edit::ensure_api_key(provider, "responses", "").is_ok());
    }
    assert!(message_edit::ensure_api_key("copilot", "cli", "").is_ok());
    assert!(message_edit::ensure_api_key("openai", "responses", "owned-fixture-key").is_ok());
}

#[test]
fn disconnected_or_invalid_http_configurations_are_rejected_before_history_mutation() {
    let messages = vec![
        json!({"role":"user","text":"Original"}),
        json!({"role":"assistant","content":"Original tail"}),
    ];
    let plan = Resend::prepare(&messages, 0, None).unwrap();
    for address in [
        "",
        "http://[invalid",
        "file:///tmp/private",
        "http://user:password@127.0.0.1/v1",
        "http://127.0.0.1/v1?bad=query",
        "http://127.0.0.1/v1#fragment",
    ] {
        let config = scoria::providers::ProviderConfig {
            id: "custom".into(),
            base_url: address.into(),
            model: "owned-fixture".into(),
            ..Default::default()
        };
        let mut history = messages.clone();
        assert!(
            scoria::providers::validate_api_config(&config)
                .and_then(|()| plan.apply(&mut history))
                .is_err(),
            "Invalid address was accepted: {address}"
        );
        assert_eq!(history, messages);
    }
    // Source custom addresses may omit their scheme, including single-label DNS
    // hosts. Validation is syntactic and must not issue a connection probe.
    for address in [
        "http://127.0.0.1:9/v1",
        "127.0.0.1:9",
        "localhost:9",
        "not-a-url",
    ] {
        assert!(
            scoria::providers::validate_api_config(&scoria::providers::ProviderConfig {
                id: "custom".into(),
                base_url: address.into(),
                model: "owned-fixture".into(),
                ..Default::default()
            })
            .is_ok(),
            "Valid source address was rejected: {address}"
        );
    }
}
