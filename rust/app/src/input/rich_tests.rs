// EntityInputHandler tests adapted from the installed GPUI input example, with rich document history and geometry.
use super::*;
use gpui::TestAppContext;
use scoria::note_document::Document;

#[gpui::test]
fn plain_native_selection_and_marked_text_keep_original_utf16_contract(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, cx| TextInput::new("", true, cx));
    window
        .update(cx, |input, window, cx| {
            input.set_text("A🙂Z", window, cx);
            input.set_selected_text_range(1..3, window, cx);
            assert_eq!(input.selected_range, 1..5);
            assert_eq!(input.text_length_utf16(window, cx), Some(4));
            input.replace_and_mark_text_in_range(Some(1..3), "é🙂", Some(1..3), window, cx);
            assert_eq!(input.text(), "Aé🙂Z");
            assert_eq!(input.marked_range, Some(1..7));
            assert_eq!(input.selected_range, 3..7);
            input.replace_and_mark_text_in_range(None, "漢", Some(1..1), window, cx);
            assert_eq!(input.text(), "A漢Z");
            input.unmark_text(window, cx);
            input.undo(&Undo, window, cx);
            assert_eq!(input.text(), "A🙂Z");
        })
        .unwrap();
}

#[gpui::test]
fn rich_ime_composition_preserves_styles_and_commits_as_one_history_step(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, cx| TextInput::new("", true, cx));
    window
        .update(cx, |input, window, cx| {
            let original = "<p>A<b>🙂</b>Z</p>";
            input.set_rich_document(
                EditDocument::new(&Document::from_html(original)),
                window,
                cx,
            );
            input.set_selected_text_range(1..3, window, cx);
            input.replace_and_mark_text_in_range(Some(1..3), "é🙂", Some(1..3), window, cx);
            assert_eq!(input.text(), "Aé🙂Z");
            assert_eq!(input.marked_text_range(window, cx), Some(1..4));
            assert_eq!(
                input.selected_text_range(false, window, cx).unwrap().range,
                2..4
            );
            assert!(input.rich_document().unwrap().html().contains("<b>é🙂</b>"));
            input.replace_and_mark_text_in_range(None, "漢", Some(1..1), window, cx);
            assert_eq!(input.text(), "A漢Z");
            assert_eq!(input.marked_range, Some(1..4));
            assert!(input.rich_document().unwrap().html().contains("<b>漢</b>"));
            input.unmark_text(window, cx);
            assert_eq!(input.undo.len(), 1);
            input.undo(&Undo, window, cx);
            assert_eq!(input.text(), "A🙂Z");
            assert_eq!(input.rich_document().unwrap().html(), original);
            assert!(
                input.rich_document().unwrap().dirty(),
                "History restoration requests a persisted save"
            );
            input.redo(&Redo, window, cx);
            assert_eq!(input.text(), "A漢Z");
            assert!(input.rich_document().unwrap().html().contains("<b>漢</b>"));
        })
        .unwrap();
}

#[gpui::test]
fn rich_cross_paragraph_utf16_replacement_retains_neighboring_inline_styles(
    cx: &mut TestAppContext,
) {
    let window = cx.add_window(|_, cx| TextInput::new("", true, cx));
    window
        .update(cx, |input, window, cx| {
            input.set_rich_document(
                EditDocument::new(&Document::from_html("<p>A<b>🙂</b></p><p><i>漢Z</i></p>")),
                window,
                cx,
            );
            input.replace_text_in_range(Some(1..5), "🦀e\u{301}", window, cx);
            assert_eq!(input.text(), "A🦀e\u{301}Z");
            let html = input.rich_document().unwrap().html();
            assert!(html.contains("<b>🦀e\u{301}</b>"));
            assert!(html.contains("<i>Z</i>"));
            let mut actual = None;
            assert_eq!(
                input
                    .text_for_range(1..3, &mut actual, window, cx)
                    .as_deref(),
                Some("🦀")
            );
            assert_eq!(actual, Some(1..3));
            input.set_selected_text_range(3..5, window, cx);
            input.format_selection(InlineFormat::Underline, window, cx);
            assert!(
                input
                    .rich_document()
                    .unwrap()
                    .html()
                    .contains("<u>e\u{301}</u>")
            );
        })
        .unwrap();
}

#[gpui::test]
fn variable_rich_rows_keep_selection_and_pointer_geometry_consistent(cx: &mut TestAppContext) {
    let (input, cx) = cx.add_window_view(|_, cx| TextInput::new("", true, cx));
    input.update_in(cx, |input, window, cx| {
            input.set_rich_document(EditDocument::new(&Document::from_html("<h1>Title</h1><p>Body words</p><h2>Heading</h2><ul class='notepad-checks'><li>Task words</li></ul>")), window, cx);
        });
    cx.run_until_parked();
    input.update_in(cx, |input, window, cx| {
        let bounds = input.last_bounds.expect("TestWindow painted the input");
        assert!(input.rows.len() >= 4);
        assert!(input.rows[0].height > input.rows[1].height);
        for row in &input.rows {
            let at = (row.end - row.start) / 2;
            let position = point(
                bounds.left() + row.inset + row.line.x_for_index(at),
                bounds.top() + row.top + row.height / 2.,
            );
            assert_eq!(input.index_for_mouse_position(position), row.start + at);
        }
        let selection = input.selection_bounds_for_range(
            0..input.text().encode_utf16().count(),
            bounds,
            window,
            cx,
        );
        assert!(selection.first().unwrap().size.height > selection[1].size.height);
        assert_eq!(
            selection.last().unwrap().origin.y,
            bounds.top() + input.rows.last().unwrap().top
        );
    });
}
