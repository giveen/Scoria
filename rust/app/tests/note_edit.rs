use note_document::Document;
use note_edit::{EditDocument, InlineFormat, ParagraphStyle};
use scoria::browser::{Browser, BrowserOptions};
use scoria::{note_document, note_edit};
use serde_json::json;

#[test]
fn unicode_replacement_and_cross_block_selection_preserve_unselected_styles() {
    let mut editor = EditDocument::new(&Document::from_html(
        "<h1>Title</h1><p>A <b>火🦀bold</b> end</p><p><i>Next</i> task</p>",
    ));
    let initial = editor.text();
    let start = initial.find('火').unwrap();
    let end = initial.find("Next").unwrap() + 4;
    editor.replace(start..end, "é\nnew").unwrap();
    assert_eq!(editor.text(), "Title\nA é\nnew task");
    assert!(editor.html().contains("<b>é</b>"));
    assert!(!editor.html().contains("🦀"));
    assert!(editor.replace(start + 1..start + 1, "invalid").is_err());
}

#[test]
fn inline_formatting_selection_toggles_and_caret_typing_is_preserved() {
    let mut editor = EditDocument::new(&Document::from_html("<p>🦀words tail</p>"));
    assert!(!editor.dirty());
    editor.format(4..9, InlineFormat::Bold).unwrap();
    assert!(editor.html().contains("<b>words</b>"));
    editor.format(4..9, InlineFormat::Italic).unwrap();
    editor.format(4..9, InlineFormat::Underline).unwrap();
    editor.format(4..9, InlineFormat::Strike).unwrap();
    editor
        .format(4..9, InlineFormat::Tone(Some("pink".into())))
        .unwrap();
    assert!(
        editor
            .html()
            .contains("<b><i><u><s><mark data-tone=\"pink\">words</mark></s></u></i></b>")
    );
    editor.format(4..9, InlineFormat::Bold).unwrap();
    assert!(!editor.paragraphs()[0].runs[1].style.bold);
    editor.format(0..0, InlineFormat::Bold).unwrap();
    editor.replace(0..0, "typed").unwrap();
    assert!(editor.html().starts_with("<h1><b>typed</b>"));
    editor.set_caret(editor.text().len());
    assert!(
        editor
            .format(0..1, InlineFormat::Tone(Some("invalid".into())))
            .is_err()
    );
}

#[test]
fn paragraph_modes_checklists_numbering_and_header_enter_remain_compatible() {
    let mut editor = EditDocument::new(&Document::from_html("<h1>Title</h1>"));
    editor.replace(5..5, "\nOne\nTwo").unwrap();
    assert_eq!(editor.paragraphs()[1].kind, ParagraphStyle::Body);
    editor
        .paragraph_style(6..13, ParagraphStyle::Checks)
        .unwrap();
    assert!(
        editor
            .html()
            .contains("<ul class=\"notepad-checks\"><li>One</li><li>Two</li></ul>")
    );
    assert_eq!(editor.stored_text(), "Title\n[ ] One\n[ ] Two");
    for kind in [
        ParagraphStyle::Numbers,
        ParagraphStyle::Bullets,
        ParagraphStyle::Mono,
        ParagraphStyle::Quote,
        ParagraphStyle::Heading,
        ParagraphStyle::Title,
    ] {
        editor.paragraph_style(6..13, kind).unwrap();
    }
}

#[test]
fn selecting_or_moving_without_changes_preserves_the_exact_saved_document() {
    let html = "<p>Title</p><p><b><i>keep unusual nesting</i></b> and &nbsp; words</p>";
    let mut editor = EditDocument::new(&Document::from_html(html));
    editor.set_caret(4);
    editor.set_caret(0);
    assert_eq!(editor.html(), html);
    assert!(!editor.dirty());
    let snapshot = editor.clone();
    editor.format(0..5, InlineFormat::Bold).unwrap();
    editor = snapshot;
    assert_eq!(editor.html(), html);
}

#[test]
fn editing_nested_checklists_and_quoted_lists_retains_their_structure() {
    let mut editor = EditDocument::new(&Document::from_html(
        "<h1>Tasks</h1><ul><li>Outer<ul class=\"notepad-checks\"><li data-done=\"true\">Inner</li></ul></li><li>Other</li></ul><blockquote><ol><li>Quoted first</li><li>Quoted next</li></ol></blockquote>",
    ));
    let before = editor.text();
    let start = before.find("Inner").unwrap();
    editor.format(start..start + 5, InlineFormat::Bold).unwrap();
    let html = editor.html();
    assert!(html.contains("<li>Outer<ul class=\"notepad-checks\"><li data-done=\"true\"><b>Inner</b></li></ul></li><li>Other</li>"), "{html}");
    assert!(
        html.contains(
            "<blockquote><ol><li>Quoted first</li><li>Quoted next</li></ol></blockquote>"
        ),
        "{html}"
    );
    assert_eq!(editor.text(), before);
}

#[test]
fn empty_page_placeholders_and_shift_enter_have_distinct_paragraph_behavior() {
    let mut empty = EditDocument::new(&Document::from_html("<p><br></p>"));
    assert_eq!(empty.text(), "");
    empty.replace(0..0, "Title").unwrap();
    empty.soft_break(5..5).unwrap();
    empty.replace(6..6, "same heading").unwrap();
    assert_eq!(empty.paragraphs().len(), 1);
    assert!(empty.html().contains("Title<br>same heading"));
    empty
        .replace(empty.text().len()..empty.text().len(), "\nBody")
        .unwrap();
    assert_eq!(empty.paragraphs().len(), 2);
    assert_eq!(empty.paragraphs()[1].kind, ParagraphStyle::Body);
}

#[test]
fn inline_format_selection_semantics_match_original_browser_commands() {
    let root = std::env::temp_dir().join(format!(
        "scoria-note-edit-reference-{}",
        uuid::Uuid::new_v4()
    ));
    let browser = Browser::launch(BrowserOptions {
        profile_dir: root.join("chrome"),
        software_rendering: true,
        test_no_sandbox: std::env::var("SCORIA_BROWSER_TEST_NO_SANDBOX").as_deref() == Ok("1"),
        ..BrowserOptions::default()
    })
    .unwrap();
    let tab = browser
        .create_tab("note-edit-reference", "about:blank")
        .unwrap();
    let mut cases = Vec::new();
    for (command, format) in [
        ("bold", InlineFormat::Bold),
        ("italic", InlineFormat::Italic),
        ("underline", InlineFormat::Underline),
        ("strikeThrough", InlineFormat::Strike),
    ] {
        for html in [
            "<p>Alpha fire 🦀 tail</p>",
            "<p>Alpha <b>fire 🦀</b> tail</p>",
        ] {
            let mut editor = EditDocument::new(&Document::from_html(html));
            let text = editor.text();
            let start = text.find("fire").unwrap();
            let end = text.find(" tail").unwrap();
            editor.format(start..end, format.clone()).unwrap();
            cases.push((
                html.to_owned(),
                text[..start].encode_utf16().count(),
                text[..end].encode_utf16().count(),
                command.to_owned(),
                editor.html(),
            ));
        }
    }
    let source = include_str!("../../../src/ui/notepad.js");
    let helpers = &source
        [source.find("const INLINE =").unwrap()..source.find("// Subheadings take").unwrap()];
    let constants = source
        .lines()
        .filter(|line| {
            line.starts_with("const HEAD_TONES =")
                || line.starts_with("const TONES =")
                || line.starts_with("const HTML_MAX =")
        })
        .collect::<Vec<_>>()
        .join("\n");
    let expression = format!(
        r#"(()=>{{{constants}
{helpers}
return {cases}.map(([html,start,end,command])=>{{const page=document.createElement('div');page.contentEditable='true';page.innerHTML=html;document.body.replaceChildren(page);page.focus();
const point=offset=>{{const walker=document.createTreeWalker(page,NodeFilter.SHOW_TEXT);let node,last;while(node=walker.nextNode()){{last=node;if(offset<=node.length)return [node,offset];offset-=node.length;}}return [last,last.length];}};
const a=point(start),b=point(end),range=document.createRange();range.setStart(...a);range.setEnd(...b);getSelection().removeAllRanges();getSelection().addRange(range);document.execCommand(command,false,null);return cleanHtml(page.innerHTML);}});
}})()"#,
        cases = json!(
            cases
                .iter()
                .map(|(html, start, end, command, _)| json!([html, start, end, command]))
                .collect::<Vec<_>>()
        )
    );
    let expected = browser.evaluate(&tab.id, &expression).unwrap();
    for (at, ((_, _, _, command, native), original)) in
        cases.iter().zip(expected.as_array().unwrap()).enumerate()
    {
        let semantic = |html: &str| {
            Document::from_html(html)
                .blocks()
                .into_iter()
                .map(|block| {
                    (
                        block.tag,
                        block
                            .spans
                            .into_iter()
                            .flat_map(|span| {
                                span.text
                                    .chars()
                                    .map(|c| (c, span.style.clone()))
                                    .collect::<Vec<_>>()
                            })
                            .collect::<Vec<_>>(),
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            semantic(native),
            semantic(original.as_str().unwrap()),
            "{command} case{at}: native={native}, original={original}"
        );
    }
    browser.shutdown().unwrap();
    drop(browser);
    let _ = std::fs::remove_dir_all(root);
}
