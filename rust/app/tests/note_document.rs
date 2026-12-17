use scoria::{
    browser::{Browser, BrowserOptions},
    note_document::{Document, HTML_MAX, Kind, Tag},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!("scoria-note-html-{}", uuid::Uuid::new_v4())))
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn html_whitelist_normalization_and_text_match_the_actual_original_dom_functions() {
    let profile = Profile::new();
    let browser = Browser::launch(BrowserOptions {
        profile_dir: profile.0.join("chrome"),
        software_rendering: true,
        test_no_sandbox: std::env::var("SCORIA_BROWSER_TEST_NO_SANDBOX").as_deref() == Ok("1"),
        ..BrowserOptions::default()
    })
    .unwrap();
    let tab = browser
        .create_tab("notes-reference", "about:blank")
        .unwrap();
    let source = include_str!("../../../src/ui/notepad.js");
    let start = source.find("const INLINE =").unwrap();
    let end = source.find("// Subheadings take").unwrap();
    let helpers = &source[start..end];
    let escape = source
        .lines()
        .find(|line| line.starts_with("const escapeHtml ="))
        .unwrap();
    let tones = source
        .lines()
        .filter(|line| {
            line.starts_with("const HEAD_TONES =")
                || line.starts_with("const TONES =")
                || line.starts_with("const HTML_MAX =")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let cases = json!([
        {"text":"A legacy note\n\n& < > \" 🦀"},
        {"html":"<h1>Title</h1><p>A <strong>bold</strong> <em>italic</em> <u>underlined</u> <del>gone</del></p>"},
        {"html":"<h3 class='untrusted' onclick='throw 1'>Third heading</h3><h4>Fourth</h4><h5>Flatten fifth</h5><p data-tone='blue'>Unmarked</p>"},
        {"html":"<p><mark data-tone='pink' style='background:url(https://invalid)'>pink</mark> <mark data-tone='unknown'><b>keep words</b></mark></p>"},
        {"html":"<ul class='other notepad-checks extra'><li data-done='true'>Finished</li><li>Next <b>exact</b> task</li></ul>"},
        {"html":"<ol start='8'><li>First</li><li>Second</li></ol><blockquote><p>Quoted\t words</p></blockquote>"},
        {"html":"<script>window.untrustedExecuted=1</script><style>body{display:none}</style><img src='https://invalid' onerror='throw 1'><iframe src='https://invalid'>fallback</iframe><p>Safe</p>"},
        {"html":"<p>zero\u{200b}width &amp; &lt;tag&gt; &quot;word&quot; &#x1f980; &nbsp;here</p><pre>zero\u{200b}width\n&lt;code&gt;&amp; \t exact</pre>"},
        {"html":"<P>Unclosed<b>bold<i>mixed</b>rest</i><DIV>Next<br>line"},
        {"html":"bare text <span>is retained in HTML</span><p>Only element lines count</p>"},
        {"html":"<ul><li>Outer<ul class='notepad-checks'><li data-done='true'>Inner</li></ul></li></ul>"},
        {"html":"<table><tr><td>table words</td></tr></table><template><p>inert template</p></template>"},
        {"html":"<p>not\u{85}whitespace \u{feff} words\u{202f}together</p>"},
        {"html":format!("<p>{}</p>", "a".repeat(HTML_MAX + 20))}
    ]);
    let expression = format!(
        r#"(()=>{{{escape}
{tones}
{helpers}
const cases={cases};
return cases.map(note=>{{const html=htmlOf(note),page=document.createElement('div');page.innerHTML=html;document.body.replaceChildren(page);return {{html,text:textOf(page)}};}});
}})()"#
    );
    let reference = browser.evaluate(&tab.id, &expression).unwrap();
    for (at, (note, original)) in cases
        .as_array()
        .unwrap()
        .iter()
        .zip(reference.as_array().unwrap())
        .enumerate()
    {
        let document = Document::from_note(note);
        assert_eq!(
            document.html(),
            original["html"].as_str().unwrap(),
            "HTML case {at}"
        );
        assert_eq!(
            document.text(),
            original["text"].as_str().unwrap(),
            "text case {at}"
        );
    }
    assert_eq!(
        browser
            .evaluate(&tab.id, "typeof window.untrustedExecuted")
            .unwrap(),
        "undefined"
    );
    browser.shutdown().unwrap();
}

#[test]
fn checklist_mutations_preserve_rich_text_and_only_change_the_selected_item() {
    let original = "<h1>Review <i>carefully</i></h1><ul class=\"notepad-checks\"><li><b>First</b> task</li><li data-done=\"true\"><mark data-tone=\"blue\">Second</mark> task</li></ul>";
    let mut document = Document::from_html(original);
    let blocks = document.blocks();
    assert_eq!(blocks.len(), 3);
    assert!(blocks[0].spans[1].style.italic);
    let first = blocks[1].checkbox.unwrap();
    assert!(!blocks[1].done);
    assert!(document.toggle_check(first));
    assert_eq!(
        document.text(),
        "Review carefully\n[x] First task\n[x] Second task"
    );
    assert!(document.html().contains("<b>First</b>"));
    assert!(
        document
            .html()
            .contains("<mark data-tone=\"blue\">Second</mark>")
    );
    assert!(document.toggle_check(first));
    assert_eq!(document.html(), original);
    let before = document.html().to_owned();
    assert!(!document.toggle_check(usize::MAX));
    assert_eq!(document.html(), before);
}

#[test]
fn deeply_nested_and_active_markup_stays_inert_without_recursive_document_operations() {
    let source = format!(
        "{}<a href='javascript:alert(1)' onclick='throw 1'>kept</a>{}",
        "<b>".repeat(6000),
        "</b>".repeat(6000)
    );
    let document = Document::from_html(&source);
    assert!(document.html().encode_utf16().count() <= HTML_MAX);
    assert!(!document.html().contains("href"));
    assert!(!document.html().contains("onclick"));
    assert!(document.nodes.iter().all(|node| matches!(
        &node.kind,
        Kind::Text(_) | Kind::Element { tag: Tag::Bold, .. }
    )));
    assert!(!document.html().contains("javascript:"));
}

#[test]
fn unicode_style_ranges_and_all_original_tones_are_preserved() {
    let document = Document::from_html(
        "<p>🦀 <b>火</b><u>é</u><s>x</s></p><h2>One</h2><h2>Two</h2><p><mark data-tone='turquoise'>sea</mark></p>",
    );
    let blocks = document.blocks();
    assert_eq!(blocks[0].tag, Tag::Title);
    assert!(blocks[0].spans[1].style.bold);
    assert!(blocks[0].spans[2].style.underline);
    assert!(blocks[0].spans[3].style.strike);
    assert_eq!(blocks[2].heading, 1);
    assert_eq!(blocks[3].spans[0].style.tone.as_deref(), Some("turquoise"));
    let _serialized: Value = json!({"html": document.html(), "text": document.text()});
}
