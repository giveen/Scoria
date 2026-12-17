use scoria::photo;
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn source_media_paragraphs_do_not_promote_inline_or_quoted_images() {
    let image = "![caption](https://example.test/p.png)";
    let cases = vec![
        image.to_owned(),
        format!("answer {image}"),
        format!("{image} answer"),
        format!("answer\n\n{image}"),
        format!("answer\n{image}"),
        format!("{image}\nanswer"),
        format!("`{image}`"),
        format!("```text\n{image}\n```"),
        format!("~~~\n{image}\n~~~"),
        format!("# {image}"),
        format!("> {image}"),
        format!("- {image}"),
        format!("- {image}\n- prose"),
        format!("- prose\n- {image}"),
        format!("- {image}\n- ![second](http://example.test/q.png)"),
        format!("1. {image}\n2. {image}"),
        format!("- [ ] {image}"),
        format!("**{image}**"),
        format!("[{image}](https://source.test)"),
        format!("[{image}](javascript:alert)"),
        format!("[{image}](mailto:person@example.test)"),
        "![caption](https://example.test/a(b).png \"title\")".into(),
        "![caption](<https://example.test/p.png>)".into(),
        "![ raw &amp; caption ](https://example.test/p.png)".into(),
        "![no](data:image/png;base64,AA==)".into(),
        "![owned](ogpic://chat/owned/0123456789abcdef0123.webp)".into(),
        "![upper](HTTPS://EXAMPLE.test/p.png)".into(),
        format!("{image} [video](https://youtu.be/abcdefghijk)"),
        format!("{image} [ordinary](https://example.test/page)"),
        format!("{image}\n![second](https://example.test/q.png)"),
        format!("\u{feff}{image}\u{a0}"),
        format!("![unclosed](https://example.test/p.png\n{image}"),
        format!("<div>\n{image}\n</div>"),
        format!("> - {image}"),
        format!("- parent\n  - {image}"),
        format!("$$\n{image}\n$$"),
        format!("\\[\n{image}\n\\]"),
        format!("    {image}"),
        format!("{image}\n---"),
        "![reference][photo]\n\n[photo]: https://example.test/p.png".into(),
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/photo_markdown.cjs"))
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
    for (text, expected) in cases.iter().zip(expected) {
        let items = photo::message_items(&json!({"role":"assistant","content":text}));
        let actual: Vec<Value> = items
            .into_iter()
            .map(|item| json!({"url":item.url,"name":item.name,"href":item.href}))
            .collect();
        // The viewer deduplicates the same URL; source block rendering can show it twice.
        let mut seen = std::collections::BTreeSet::new();
        let expected: Vec<Value> = expected
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| seen.insert(item["url"].clone().to_string()))
            .cloned()
            .collect();
        assert_eq!(actual, expected, "source markdown: {text}");
    }
}
