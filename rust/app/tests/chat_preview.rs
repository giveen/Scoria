use scoria::chat_preview;
use serde_json::json;
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn actual_source_markdown_preview_rules_and_utf16_length() {
    let mut cases = vec![
        "",
        "ordinary words",
        "# Heading\n\nActual **prose** here",
        "# Only heading",
        "| A | B |\n| --- | --- |\n| 1 | 2 |",
        "```mermaid\ngraph TD; A-->B\n```\nAfter drawing",
        "before ```unclosed\ncode",
        "![image](ogpic://chat/id/a.webp) then [read this](https://example.invalid)",
        "<details><summary>read</summary> words</details>",
        "**bold** __bold__ ~~gone~~ `code` *italic* _italic_",
        "word_underscore_ word*asterisk* _a_! *b*!",
        "***triple*** **outer _inner_**",
        "> Quote\n- item\n1. item\n2) item",
        "# Header\n|table|\nSentence after.",
        "# Header\n|table|",
        "**a\nb** __a\nb__ ~~a\nb~~",
        "a ** ** b",
        "a _ _ b",
        "`one` and `two`",
        "😀 Unicode café Ελληνικά",
        "_*x*_",
        "**first**__second__~~third~~",
        "__a\rb__ __a\u{2028}b__ **a\u{2029}b**",
        "\u{feff}Words\u{feff} and\u{a0}text",
        "\u{85}words\u{85} remain",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect::<Vec<_>>();
    cases.push("😀".repeat(71));
    cases.push("a".repeat(141));
    let atoms = [
        "a", "b", " ", "*", "_", "~", "`", "\n", "|", "#", "[", "]", "(", ")", "<", ">",
    ];
    let mut seed = 37u64;
    for _ in 0..256 {
        let mut text = String::new();
        for _ in 0..48 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            text.push_str(atoms[((seed >> 32) as usize) % atoms.len()]);
        }
        cases.push(text);
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-chat-preview.cjs"))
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
        .write_all(json!(cases).to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<String> = serde_json::from_slice(&output.stdout).unwrap();
    for (case, expected) in cases.iter().zip(expected) {
        assert_eq!(chat_preview::plain(case), expected, "{case}");
    }
}

#[test]
fn guarded_index_never_exposes_preview_even_with_clear_cached_words() {
    let preview = json!({"text":"PRIVATE","mine":true,"photo":"data:image/png;base64,private"});
    assert_eq!(
        chat_preview::cached_words(&json!({"lock":{},"preview":preview}), "You:"),
        ""
    );
    assert_eq!(
        chat_preview::cached_words(&json!({"preview":preview}), "You:"),
        "You: PRIVATE"
    );
    assert_eq!(
        chat_preview::cached_words(&json!({"preview":{"text":"Response","mine":false}}), "You:"),
        "Response"
    );
}

#[test]
fn actual_source_latest_words_image_video_posters_and_multi_choice() {
    let cases = json!([
        [],
        [{"role":"user","text":"Question","content":"cached body"},{"role":"assistant","content":"# Heading\nActual answer"},{"role":"tool","content":"INTERNAL_TOOL_OUTPUT"}],
        [{"role":"user","text":"Question"},{"role":"assistant","content":"![local](ogpic://chat/owner/picture.webp)"}],
        [{"role":"assistant","content":"Old answer"},{"role":"user","text":"","content":[]}],
        [{"role":"user","text":null,"content":"Fallback content"}],
        [{"role":"user","text":0,"content":"Ignored fallback"}],
        [{"role":"user","text":42}],
        [{"role":"assistant","content":"before ![mixed](ogpic://chat/owner/mixed.webp) prose ![last](ogpic://chat/owner/last.webp)"}],
        [{"role":"assistant","content":"![safe](https://upload.wikimedia.org/wikipedia/example.jpg) ![unsafe](https://example.invalid/private-tail)"}],
        [{"role":"user","text":"Image files","attachments":[{"name":"one.png","image":true},{"name":"two.png","image":true},{"name":"file.pdf"}],"content":[{"type":"image_url","image_url":{"url":"data:image/png;base64,ONE"}},{"type":"image_url","image_url":{"url":"data:image/png;base64,TWO"}},{"type":"image_url","image_url":{"url":"data:image/png;base64,PDF_PAGE"}}]}],
        [{"role":"user","text":"Video","attachments":[{"name":"video.mp4","video":{"poster":"data:image/jpeg;base64,POSTER","duration":5}}],"content":[]}],
        [{"role":"multi","picked":"second","responses":[{"slot":"first","content":"First answer"},{"slot":"second","content":"Chosen ![image](ogpic://chat/owner/chosen.webp)"}]}],
        [{"role":"multi","picked":"missing","responses":[{"slot":"empty","content":""},{"slot":"other","content":"Fallback answer"}]}],
        [{"role":"user","text":"Previous question"},{"role":"multi","picked":"empty-steps","responses":[{"slot":"first","content":"Unselected words"},{"slot":"empty-steps","content":"","steps":[{"role":"tool","content":"hidden"}]}]}]
    ]);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let mut child = Command::new("node")
        .arg(root.join("rust/scripts/record-chat-preview.cjs"))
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
        .write_all(json!({"messages":cases}).to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (messages, expected) in cases.as_array().unwrap().iter().zip(expected) {
        assert_eq!(
            chat_preview::of(messages.as_array().unwrap()),
            expected,
            "{messages}"
        );
    }
}

#[test]
fn cached_thumbnail_is_112px_and_preserves_rgb_channels_after_gpui_decode() {
    use base64::Engine;
    let original = image::RgbImage::from_pixel(80, 40, image::Rgb([16, 176, 80]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(original)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let url = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes.into_inner())
    );
    let cached =
        chat_preview::data_thumbnail(&url, &std::sync::atomic::AtomicBool::new(false)).unwrap();
    assert_eq!(
        chat_preview::data_thumbnail(&cached, &std::sync::atomic::AtomicBool::new(false)).unwrap(),
        cached
    );
    let decoded = image::load_from_memory(
        &base64::engine::general_purpose::STANDARD
            .decode(cached.split_once(',').unwrap().1)
            .unwrap(),
    )
    .unwrap()
    .into_rgb8();
    assert_eq!(decoded.dimensions(), (112, 112));
    let pixel = decoded.get_pixel(50, 50);
    assert!(
        (i16::from(pixel[0]) - 16).abs() < 4
            && (i16::from(pixel[1]) - 176).abs() < 4
            && (i16::from(pixel[2]) - 80).abs() < 4
    );
    assert!(
        chat_preview::data_thumbnail(
            "data:text/plain;base64,bm90IGEgcGljdHVyZQ==",
            &std::sync::atomic::AtomicBool::new(false)
        )
        .is_err()
    );
}
