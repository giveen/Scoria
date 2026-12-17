//! Real shaped input/IME geometry for Rules-only typography; no platform services.
use super::*;
use gpui::TestAppContext;
struct FieldFrame(Entity<TextInput>);
struct InlineFieldFrame(Entity<TextInput>);
impl gpui::Render for InlineFieldFrame {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = (f32::from(self.0.read(cx).design_ink_width(window)).ceil() + 23.).max(48.);
        div().size_full().child(
            div()
                .w(design(width))
                .h(design(28.))
                .px(design(10.))
                .py(design(3.5))
                .child(self.0.clone()),
        )
    }
}
impl gpui::Render for FieldFrame {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().flex_col().child(self.0.clone())
    }
}

#[gpui::test]
fn measured_rules_inline_ink_keeps_the_first_glyph_and_caret_visible(cx: &mut TestAppContext) {
    for zoom in [0.8, 1., 1.25, 2.] {
        for (code, text) in [
            (true, "Bash(git *)"),
            (false, "Wide W and narrow iii"),
            (false, "A🙂漢字 e\u{301}"),
        ] {
            let mut field = None;
            let (_, visual) = cx.add_window_view(|window, cx| {
                window.set_rem_size(px(16. * zoom));
                let input = cx.new(|cx| TextInput::new("", false, cx));
                field = Some(input.clone());
                InlineFieldFrame(input)
            });
            let input = field.unwrap();
            input.update_in(visual, |input, window, cx| {
                input.set_typography(
                    if code { 13. } else { 14. },
                    if code { 19.5 } else { 21. },
                    code,
                    cx,
                );
                input.set_font_family(
                    if code {
                        "DejaVu Sans Mono"
                    } else {
                        "Noto Sans"
                    }
                    .into(),
                    cx,
                );
                input.set_font_weight(FontWeight::MEDIUM, cx);
                input.set_text(text, window, cx);
            });
            visual.run_until_parked();
            input.update_in(visual,|input,window,cx|{
                let bounds=input.last_bounds.unwrap();let row=&input.rows[0];
                assert!(input.scroll.offset().x>=px(-0.1),"The full Source-sized field must not scroll away its first glyph at zoom{zoom}: {:?}",input.scroll.offset());
                assert!(row.line.width()<=bounds.size.width,"All actual ink fits");
                assert_eq!(input.index_for_mouse_position(point(bounds.left(),bounds.top()+row.height/2.)),0);
                let caret=input.bounds_for_range(text.encode_utf16().count()..text.encode_utf16().count(),bounds,window,cx).unwrap();assert!(caret.right()<=bounds.right());
            });
        }
    }
}

#[gpui::test]
fn rules_typography_centered_name_keeps_pointer_selection_and_ime(cx: &mut TestAppContext) {
    for zoom in [0.8, 1., 1.25, 2.] {
        let (input, visual) = cx.add_window_view(|window, cx| {
            window.set_rem_size(px(16. * zoom));
            TextInput::new("", false, cx)
        });
        input.update_in(visual, |input, window, cx| {
            input.set_typography(15., 22.5, false, cx);
            input.set_font_weight(FontWeight(650.), cx);
            input.set_centered(cx);
            input.set_text("A🙂漢字Z", window, cx);
        });
        visual.run_until_parked();
        input.update_in(visual, |input, window, cx| {
            let bounds = input.last_bounds.expect("Name field painted");
            let row = &input.rows[0];
            assert_eq!(input.line_height, px(22.5 * zoom));
            assert!(row.inset > px(0.));
            for (at, _) in input.text().char_indices() {
                let position = point(
                    bounds.left() + row.inset + row.line.x_for_index(at),
                    bounds.top() + row.height / 2.,
                );
                assert_eq!(input.index_for_mouse_position(position), at, "Zoom {zoom}");
            }
            input.set_selected_text_range(1..3, window, cx);
            let boxes = input.selection_bounds_for_range(1..3, bounds, window, cx);
            assert!(boxes[0].left() > bounds.left());
            assert!(boxes[0].size.width > px(0.));
            input.replace_and_mark_text_in_range(Some(1..3), "é🙂", Some(1..3), window, cx);
            assert_eq!(
                input.selected_text_range(false, window, cx).unwrap().range,
                2..4
            );
        });
        visual.run_until_parked();
        input.update_in(visual, |input, window, cx| {
            let bounds = input.last_bounds.unwrap();
            let marked = input.bounds_for_range(2..4, bounds, window, cx).unwrap();
            assert!(marked.left() >= bounds.left() && marked.right() <= bounds.right());
            input.unmark_text(window, cx);
            input.undo(&Undo, window, cx);
            assert_eq!(input.text(), "A🙂漢字Z");
        });
    }
}

#[gpui::test]
fn rules_wrapped_unicode_auto_height_obeys_source_cap_at_each_zoom(cx: &mut TestAppContext) {
    for zoom in [0.8, 1., 1.25, 2.] {
        let mut field = None;
        let (_, visual) = cx.add_window_view(|window, cx| {
            window.set_rem_size(px(16. * zoom));
            let input = cx.new(|cx| TextInput::new("", true, cx));
            field = Some(input.clone());
            FieldFrame(input)
        });
        let input = field.unwrap();
        input.update_in(visual, |input, window, cx| {
            input.set_typography(14., 18., false, cx);
            input.set_auto_height(Some(124.), cx);
            input.set_text("Owned 🙂漢字 wrapped rule words ".repeat(200), window, cx);
        });
        visual.run_until_parked();
        input.update_in(visual, |input, window, cx| {
            let bounds = input.last_bounds.expect("Capped input painted");
            assert!(input.rows.len() > 7, "Actual shaped Unicode must wrap");
            assert_eq!(input.line_height, px(18. * zoom));
            assert!(
                input.scroll.bounds().size.height <= px(124. * zoom + 1.),
                "zoom{zoom} scroll{:?} content{:?}",
                input.scroll.bounds(),
                bounds
            );
            assert!(
                bounds.size.height > input.scroll.bounds().size.height,
                "The cap limits the viewport, preserving scrollable content"
            );
            input.set_selected_text_range(0..5, window, cx);
            assert!(
                input
                    .bounds_for_range(0..5, bounds, window, cx)
                    .unwrap()
                    .size
                    .width
                    > px(0.)
            );
            input.set_text("One line", window, cx);
        });
        visual.run_until_parked();
        input.update_in(visual,|input,_,_|{assert_eq!(input.rows.len(),1);assert!(input.last_bounds.unwrap().size.height<=px(18.*zoom+1.),"Shortening restores intrinsic height: zoom{zoom}, bounds{:?}, rows{}, count{}, content{:?}",input.last_bounds,input.rows.len(),input.row_count,input.content_height);});
    }
}
