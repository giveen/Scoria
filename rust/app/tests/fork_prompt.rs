use scoria::fork_prompt::prepare;
use serde_json::json;

#[test]
fn edited_cached_bodies_match_actual_original_user_content_for_eighteen_source_cases() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new("node")
        .arg(root.join("rust/scripts/record-fork-prompts.cjs"))
        .arg(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cases: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cases.len(), 18);
    for case in cases {
        let next = prepare(
            &case["entry"],
            "Changed question",
            &[],
            case["agent"].as_bool().unwrap(),
        )
        .unwrap();
        assert_eq!(next["content"], case["changed"], "{}", case["name"]);
        assert_eq!(next["attachments"], case["entry"]["attachments"]);
    }
}
#[test]
fn original_cached_documents_video_metadata_and_native_blocks_survive_text_change() {
    let entry = json!({"role":"user","text":"Question","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}},{"type":"provider_future","sealed":"opaque"},{"type":"text","text":"<file name=\"saved.txt\">\nCACHED_ONLY\n</file>\n\nQuestion"}],"attachments":[{"name":"saved.txt","future":true},{"name":"video.mp4","video":{"path":"/never/reopen","duration":5}}],"native":{"signature":"keep-exact"}});
    let next = prepare(&entry, "Edited", &[], false).unwrap();
    assert_eq!(next["attachments"], entry["attachments"]);
    assert_eq!(next["native"], entry["native"]);
    assert_eq!(next["content"][0], entry["content"][0]);
    assert_eq!(next["content"][1], entry["content"][1]);
    assert_eq!(
        next["content"][2]["text"],
        "<file name=\"saved.txt\">\nCACHED_ONLY\n</file>\n\nEdited"
    );
    assert_eq!(prepare(&entry, "Question", &[], false).unwrap(), entry);
}
#[test]
fn ambiguous_or_unknown_text_layout_fails_without_mutating_snapshot() {
    for content in [
        json!([{"type":"text","text":"Question"},{"type":"text","text":"Question"}]),
        json!({"provider_body":"Question"}),
        json!("unknown question layout"),
    ] {
        let entry = json!({"role":"user","text":"Question","content":content});
        let before = entry.clone();
        assert!(prepare(&entry, "Edited", &[], true).is_err());
        assert_eq!(entry, before);
    }
}
#[test]
fn image_only_prompt_and_new_files_preserve_original_parts_and_raw_metadata() {
    let entry = json!({"role":"user","text":"","content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}],"attachments":[{"name":"old.png","image":true,"opaque":7}]});
    let extra = scoria::attachments::Attachment {
        name: "extra.txt".into(),
        payload: scoria::attachments::Payload {
            kind: "text".into(),
            text: "NEW_CACHED_BYTES".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let next = prepare(&entry, "Caption", &[extra], false).unwrap();
    assert_eq!(next["content"][0], entry["content"][0]);
    assert_eq!(next["attachments"][0], entry["attachments"][0]);
    assert!(next["content"].to_string().contains("Caption"));
    assert!(next["content"].to_string().contains("NEW_CACHED_BYTES"));
}

#[test]
fn explicit_image_removal_preserves_pdf_pages_provider_parts_and_other_metadata() {
    let entry = json!({"role":"user","text":"Question","attachments":[{"name":"own.png","image":true,"opaque":7},{"name":"doc.pdf","pdf":{"pages":1}}],"content":[{"type":"text","text":"Image own.png"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}},{"type":"provider_future","signature":"keep"},{"type":"text","text":"Page 1 of doc.pdf"},{"type":"image_url","image_url":{"url":"data:image/png;base64,BB=="}},{"type":"text","text":"Question"}]});
    let next = scoria::fork_prompt::remove_image(&entry, 0).unwrap();
    assert_eq!(
        next["attachments"],
        json!([{"name":"doc.pdf","pdf":{"pages":1}}])
    );
    assert_eq!(
        next["content"],
        json!([{"type":"provider_future","signature":"keep"},{"type":"text","text":"Page 1 of doc.pdf"},{"type":"image_url","image_url":{"url":"data:image/png;base64,BB=="}},{"type":"text","text":"Question"}])
    );
    assert!(scoria::fork_prompt::remove_image(&entry, 1).is_err());
    let image = json!({"role":"user","text":"","attachments":[{"image":true}],"content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}]});
    assert!(
        prepare(
            &scoria::fork_prompt::remove_image(&image, 0).unwrap(),
            "",
            &[],
            false
        )
        .is_err()
    );
}

#[test]
fn question_equal_to_generated_image_label_edits_only_source_final_body() {
    let entry = json!({"role":"user","text":"Image own.png","attachments":[{"name":"own.png","image":true}],"content":[{"type":"text","text":"Image own.png"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}},{"type":"text","text":"Image own.png"}]});
    let next = prepare(&entry, "Changed question", &[], false).unwrap();
    assert_eq!(next["content"][0], entry["content"][0]);
    assert_eq!(next["content"][2]["text"], "Changed question");
    let ambiguous = json!({"role":"user","text":"Image own.png","attachments":[{"name":"own.png","image":true}],"content":[{"type":"text","text":"Image own.png"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}}]});
    assert!(scoria::fork_prompt::remove_image(&ambiguous, 0).is_err());
}

#[test]
fn added_images_stay_before_pdf_pages_and_later_text_edits_keep_all_cached_files() {
    let entry = json!({"role":"user","text":"Question","attachments":[{"name":"old.png","image":true},{"name":"old.pdf"}],"content":[{"type":"text","text":"Image old.png"},{"type":"image_url","image_url":{"url":"data:image/png;base64,AA=="}},{"type":"text","text":"Page 1 of old.pdf"},{"type":"image_url","image_url":{"url":"data:image/png;base64,BB=="}},{"type":"text","text":"<file name=\"old.pdf\">CACHED_PDF</file>\n\nQuestion"}]});
    let image = scoria::attachments::Attachment {
        name: "new.png".into(),
        image: true,
        payload: scoria::attachments::Payload {
            kind: "image".into(),
            url: "data:image/png;base64,CC==".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let text = scoria::attachments::Attachment {
        name: "new.txt".into(),
        payload: scoria::attachments::Payload {
            kind: "text".into(),
            text: "NEW_FILE_CACHE".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let next = prepare(&entry, "Question", &[image, text], false).unwrap();
    assert_eq!(
        scoria::fork_prompt::image_urls(&next).unwrap(),
        vec![
            "data:image/png;base64,AA==",
            "data:image/png;base64,CC==",
            "data:image/png;base64,BB=="
        ]
    );
    let removed = scoria::fork_prompt::remove_image(&next, 2).unwrap();
    assert_eq!(
        scoria::fork_prompt::image_urls(&removed).unwrap(),
        vec!["data:image/png;base64,AA==", "data:image/png;base64,BB=="]
    );
    let edited = prepare(&removed, "Changed again", &[], false).unwrap();
    let body = edited["content"].to_string();
    assert!(
        body.contains("CACHED_PDF")
            && body.contains("NEW_FILE_CACHE")
            && body.contains("Changed again")
    );
}
