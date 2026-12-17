use crate::size_ui::design;
// Native input handling adapted from zed-industries/gpui's examples/input.rs.
// Copyright Zed Industries, Inc. Licensed under Apache-2.0.
// https://github.com/zed-industries/gpui/blob/main/crates/gpui/examples/input.rs
// Scoria adds wrapped multiline layout, history, masked fields and Change/Submit events.

use gpui::Role;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontWeight, GlobalElementId,
    KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad,
    Pixels, Point, ScrollHandle, ShapedLine, SharedString, Style, TextRun, UTF16Selection, Window,
    actions, div, fill, point, prelude::*, px, relative, rgb, rgba, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;
mod rich;
#[cfg(test)]
mod rules_tests;

actions!(
    scoria_input,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        Home,
        End,
        DocumentHome,
        DocumentEnd,
        SelectHome,
        SelectEnd,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
        Enter,
        Newline,
        RichBold,
        RichItalic,
        RichUnderline
    ]
);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, Some("ScoriaInput")),
        KeyBinding::new("delete", Delete, Some("ScoriaInput")),
        KeyBinding::new("left", Left, Some("ScoriaInput")),
        KeyBinding::new("right", Right, Some("ScoriaInput")),
        KeyBinding::new("up", Up, Some("ScoriaInput")),
        KeyBinding::new("down", Down, Some("ScoriaInput")),
        KeyBinding::new("shift-left", SelectLeft, Some("ScoriaInput")),
        KeyBinding::new("shift-right", SelectRight, Some("ScoriaInput")),
        KeyBinding::new("shift-up", SelectUp, Some("ScoriaInput")),
        KeyBinding::new("shift-down", SelectDown, Some("ScoriaInput")),
        KeyBinding::new("home", Home, Some("ScoriaInput")),
        KeyBinding::new("end", End, Some("ScoriaInput")),
        KeyBinding::new("shift-home", SelectHome, Some("ScoriaInput")),
        KeyBinding::new("shift-end", SelectEnd, Some("ScoriaInput")),
        KeyBinding::new("ctrl-home", DocumentHome, Some("ScoriaInput")),
        KeyBinding::new("ctrl-end", DocumentEnd, Some("ScoriaInput")),
        KeyBinding::new("ctrl-a", SelectAll, Some("ScoriaInput")),
        KeyBinding::new("ctrl-v", Paste, Some("ScoriaInput")),
        KeyBinding::new("ctrl-c", Copy, Some("ScoriaInput")),
        KeyBinding::new("ctrl-x", Cut, Some("ScoriaInput")),
        KeyBinding::new("ctrl-z", Undo, Some("ScoriaInput")),
        KeyBinding::new("ctrl-shift-z", Redo, Some("ScoriaInput")),
        KeyBinding::new("ctrl-y", Redo, Some("ScoriaInput")),
        KeyBinding::new("cmd-a", SelectAll, Some("ScoriaInput")),
        KeyBinding::new("cmd-v", Paste, Some("ScoriaInput")),
        KeyBinding::new("cmd-c", Copy, Some("ScoriaInput")),
        KeyBinding::new("cmd-x", Cut, Some("ScoriaInput")),
        KeyBinding::new("cmd-z", Undo, Some("ScoriaInput")),
        KeyBinding::new("cmd-shift-z", Redo, Some("ScoriaInput")),
        KeyBinding::new("ctrl-b", RichBold, Some("ScoriaInput")),
        KeyBinding::new("cmd-b", RichBold, Some("ScoriaInput")),
        KeyBinding::new("ctrl-i", RichItalic, Some("ScoriaInput")),
        KeyBinding::new("cmd-i", RichItalic, Some("ScoriaInput")),
        KeyBinding::new("ctrl-u", RichUnderline, Some("ScoriaInput")),
        KeyBinding::new("cmd-u", RichUnderline, Some("ScoriaInput")),
        KeyBinding::new("enter", Enter, Some("ScoriaInput")),
        KeyBinding::new("shift-enter", Newline, Some("ScoriaInput")),
    ]);
}

#[derive(Clone, Debug)]
pub enum InputEvent {
    Change,
    Submit,
}

#[derive(Clone)]
struct Snapshot {
    content: SharedString,
    selection: Range<usize>,
    reversed: bool,
    rich: Option<scoria::note_edit::EditDocument>,
}

#[derive(Clone)]
struct Row {
    start: usize,
    end: usize,
    line: ShapedLine,
    top: Pixels,
    height: Pixels,
    inset: Pixels,
    marker: Option<String>,
}

pub struct TextInput {
    focus_handle: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    rows: Vec<Row>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    multiline: bool,
    submit_on_enter: bool,
    masked: bool,
    text_color: u32,
    muted_color: u32,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    composition_before: Option<Snapshot>,
    scroll: ScrollHandle,
    line_height: Pixels,
    // Width is learned in prepaint; subsequent frames use the exact row count.
    row_count: usize,
    scroll_to_caret: bool,
    rich: Option<scoria::note_edit::EditDocument>,
    rich_soft_break: bool,
    content_height: Pixels,
    typography: Option<(f32, f32, bool)>,
    auto_height: bool,
    maximum_height: Option<f32>,
    weight: Option<FontWeight>,
    centered: bool,
    family: Option<SharedString>,
}

impl EventEmitter<InputEvent> for TextInput {}

impl TextInput {
    pub fn new(
        placeholder: impl Into<SharedString>,
        multiline: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus_handle: cx.focus_handle().tab_stop(true).tab_index(0),
            content: "".into(),
            placeholder: placeholder.into(),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            rows: Vec::new(),
            last_bounds: None,
            is_selecting: false,
            multiline,
            submit_on_enter: true,
            masked: false,
            text_color: 0xe8ebee,
            muted_color: 0x838d97,
            undo: Vec::new(),
            redo: Vec::new(),
            composition_before: None,
            scroll: ScrollHandle::new(),
            line_height: px(24.),
            row_count: 1,
            scroll_to_caret: false,
            rich: None,
            rich_soft_break: false,
            content_height: px(24.),
            typography: None,
            auto_height: false,
            maximum_height: None,
            weight: None,
            centered: false,
            family: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }
    pub fn is_multiline(&self) -> bool {
        self.multiline
    }
    /// Intrinsic one-line ink width in unzoomed design points, with the same
    /// configured font/run used by Rules painting. This does not change layout.
    pub fn design_ink_width(&self, window: &Window) -> Pixels {
        let (size, _, mono) = self.typography.unwrap_or((15., 24., false));
        let font = gpui::Font {
            family: self
                .family
                .clone()
                .unwrap_or_else(|| if mono { "monospace" } else { ".SystemUIFont" }.into()),
            weight: self.weight.unwrap_or_default(),
            ..Default::default()
        };
        let zoom = crate::size_ui::zoom(window);
        window
            .text_system()
            .shape_line(
                self.content.clone(),
                px(size * zoom),
                &[TextRun {
                    len: self.content.len(),
                    font,
                    color: rgb(self.text_color).into(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width()
            / zoom
    }
    pub fn set_font_weight(&mut self, weight: FontWeight, cx: &mut Context<Self>) {
        if self.weight != Some(weight) {
            self.weight = Some(weight);
            cx.notify();
        }
    }
    pub fn set_centered(&mut self, cx: &mut Context<Self>) {
        if !self.centered {
            self.centered = true;
            cx.notify();
        }
    }
    pub fn set_font_family(&mut self, family: SharedString, cx: &mut Context<Self>) {
        if self.family.as_ref() != Some(&family) {
            self.family = Some(family);
            cx.notify();
        }
    }
    /// Design-space typography; input layout and IME geometry use the same metrics.
    pub fn set_typography(&mut self, size: f32, line: f32, mono: bool, cx: &mut Context<Self>) {
        if size.is_finite()
            && line.is_finite()
            && size > 0.
            && line >= size
            && self.typography != Some((size, line, mono))
        {
            self.typography = Some((size, line, mono));
            cx.notify();
        }
    }
    /// Let the shaped rows determine the field's height, optionally capping its viewport.
    pub fn set_auto_height(&mut self, maximum: Option<f32>, cx: &mut Context<Self>) {
        if maximum.is_some_and(|height| !height.is_finite() || height <= 0.) {
            return;
        }
        if !self.auto_height || self.maximum_height != maximum {
            self.auto_height = true;
            self.maximum_height = maximum;
            cx.notify();
        }
    }
    pub fn set_placeholder(&mut self, placeholder: String, cx: &mut Context<Self>) {
        if self.placeholder.as_ref() != placeholder {
            self.placeholder = placeholder.into();
            cx.notify();
        }
    }

    pub fn set_text(
        &mut self,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.rich = None;
        self.content = text.into();
        if !self.multiline {
            self.content = self.content.replace(['\r', '\n'], " ").into();
        }
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.composition_before = None;
        self.undo.clear();
        self.redo.clear();
        self.changed(window, cx);
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_text("", window, cx);
    }
    pub fn set_external_text(&mut self, text: String, cx: &mut Context<Self>) {
        if self.text() == text {
            return;
        }
        self.content = text.into();
        self.selected_range = self.content.len()..self.content.len();
        self.selection_reversed = false;
        self.marked_range = None;
        self.composition_before = None;
        self.undo.clear();
        self.redo.clear();
        self.scroll_to_caret = true;
        cx.notify();
    }
    pub fn set_colors(&mut self, text: u32, muted: u32, cx: &mut Context<Self>) {
        if self.text_color == text && self.muted_color == muted {
            return;
        }
        self.text_color = text;
        self.muted_color = muted;
        cx.notify();
    }
    pub fn set_masked(&mut self, masked: bool, cx: &mut Context<Self>) {
        self.masked = masked;
        cx.notify();
    }
    pub fn set_submit_on_enter(&mut self, submit: bool, cx: &mut Context<Self>) {
        self.submit_on_enter = submit;
        cx.notify();
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            content: self.content.clone(),
            selection: self.selected_range.clone(),
            reversed: self.selection_reversed,
            rich: self.rich.clone(),
        }
    }

    fn record_undo(&mut self) {
        self.undo.push(self.snapshot());
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn restore(&mut self, snapshot: Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        self.content = snapshot.content;
        self.selected_range = snapshot.selection;
        self.selection_reversed = snapshot.reversed;
        self.rich = snapshot.rich;
        if let Some(document) = &mut self.rich {
            document.request_save();
        }
        self.marked_range = None;
        self.composition_before = None;
        self.changed(window, cx);
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_to_caret = true;
        // Geometry belongs to the previous value until this frame has been laid out.
        self.rows.clear();
        window.notify_text_input_changed(&self.focus_handle);
        cx.emit(InputEvent::Change);
        cx.notify();
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(previous, window, cx);
        }
    }
    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(next, window, cx);
        }
    }
    fn enter(&mut self, _: &Enter, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_range.is_none() {
            if self.multiline && !self.submit_on_enter {
                self.replace_text_in_range(None, "\n", window, cx);
            } else {
                cx.emit(InputEvent::Submit);
            }
        }
    }
    fn newline(&mut self, _: &Newline, window: &mut Window, cx: &mut Context<Self>) {
        self.rich_soft_break = self.rich.is_some();
        if self.multiline {
            self.replace_text_in_range(None, "\n", window, cx);
        }
        self.rich_soft_break = false;
    }
    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let index = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.move_to(index, window, cx);
    }
    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let index = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.move_to(index, window, cx);
    }
    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
    }
    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
    }
    fn vertical(&mut self, delta: isize, select: bool, window: &Window, cx: &mut Context<Self>) {
        let Some((row, x)) = self.cursor_row_x() else {
            return;
        };
        let target =
            (row as isize + delta).clamp(0, self.rows.len().saturating_sub(1) as isize) as usize;
        let line = &self.rows[target];
        let index =
            line.start + self.source_index(line, line.line.closest_index_for_x(x - line.inset));
        if select {
            self.select_to(index, window, cx);
        } else {
            self.move_to(index, window, cx);
        }
    }
    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, false, window, cx);
    }
    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, false, window, cx);
    }
    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1, true, window, cx);
    }
    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1, true, window, cx);
    }
    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }
    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.content[..self.cursor_offset()]
            .rfind('\n')
            .map_or(0, |n| n + 1);
        self.move_to(at, window, cx);
    }
    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.cursor_offset();
        let end = self.content[at..]
            .find('\n')
            .map_or(self.content.len(), |n| at + n);
        self.move_to(end, window, cx);
    }
    fn document_home(&mut self, _: &DocumentHome, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }
    fn document_end(&mut self, _: &DocumentEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }
    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.content[..self.cursor_offset()]
            .rfind('\n')
            .map_or(0, |n| n + 1);
        self.select_to(at, window, cx);
    }
    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        let at = self.cursor_offset();
        let end = self.content[at..]
            .find('\n')
            .map_or(self.content.len(), |n| at + n);
        self.select_to(end, window, cx);
    }
    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.previous_boundary(self.cursor_offset()), window, cx);
        }
        if !self.selected_range.is_empty() {
            self.replace_text_in_range(None, "", window, cx);
        }
    }
    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected_range.is_empty() {
            self.select_to(self.next_boundary(self.cursor_offset()), window, cx);
        }
        if !self.selected_range.is_empty() {
            self.replace_text_in_range(None, "", window, cx);
        }
    }
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }
    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
        }
    }
    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.masked && !self.selected_range.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.content[self.selected_range.clone()].to_string(),
            ));
            self.replace_text_in_range(None, "", window, cx);
        }
    }
    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle, cx);
        window.request_virtual_keyboard();
        if self.toggle_rich_marker(event.position, window, cx) {
            return;
        }
        self.is_selecting = true;
        let at = self.index_for_mouse_position(event.position);
        if event.click_count >= 3 {
            self.selected_range = 0..self.content.len();
            self.selection_reversed = false;
        } else if event.click_count == 2 {
            let word = self
                .content
                .unicode_word_indices()
                .find(|(start, word)| *start <= at && at <= start + word.len());
            self.selected_range = word.map_or(at..at, |(start, word)| start..start + word.len());
            self.selection_reversed = false;
        } else if event.modifiers.shift {
            self.select_to(at, window, cx);
        } else {
            self.move_to(at, window, cx);
        }
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }
    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }
    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_selecting {
            self.select_to(self.index_for_mouse_position(event.position), window, cx);
        }
    }
    fn move_to(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        self.scroll_to_caret = true;
        self.selected_range = at..at;
        if let Some(document) = &mut self.rich {
            document.set_caret(at);
        }
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }
    fn select_to(&mut self, at: usize, window: &Window, cx: &mut Context<Self>) {
        self.scroll_to_caret = true;
        let anchor = if self.selection_reversed {
            self.selected_range.end
        } else {
            self.selected_range.start
        };
        self.selected_range = anchor.min(at)..anchor.max(at);
        if let Some(document) = &mut self.rich {
            document.set_caret(at);
        }
        self.selection_reversed = at < anchor;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }
    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }
    fn cursor_row_x(&self) -> Option<(usize, Pixels)> {
        let at = self.cursor_offset();
        let (n, row) = self
            .rows
            .iter()
            .enumerate()
            .rev()
            .find(|(_, row)| row.start <= at)?;
        Some((
            n,
            row.inset
                + row.line.x_for_index(
                    self.display_index(row, at.saturating_sub(row.start).min(row.end - row.start)),
                ),
        ))
    }
    fn display_index(&self, row: &Row, relative: usize) -> usize {
        if self.masked {
            self.content[row.start..row.start + relative]
                .chars()
                .count()
                * '•'.len_utf8()
        } else {
            relative
        }
    }
    fn source_index(&self, row: &Row, display: usize) -> usize {
        if self.masked {
            self.content[row.start..row.end]
                .char_indices()
                .nth(display / '•'.len_utf8())
                .map_or(row.end - row.start, |(n, _)| n)
        } else {
            display.min(row.end - row.start)
        }
    }
    fn index_for_mouse_position(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.last_bounds else {
            return 0;
        };
        if self.rows.is_empty() || self.content.is_empty() {
            return 0;
        }
        let y = position.y - bounds.top();
        let n = self
            .rows
            .iter()
            .position(|row| y < row.top + row.height)
            .unwrap_or(self.rows.len() - 1);
        let row = &self.rows[n.min(self.rows.len() - 1)];
        row.start
            + self.source_index(
                row,
                row.line
                    .closest_index_for_x(position.x - bounds.left() - row.inset),
            )
    }
    fn previous_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .rev()
            .find_map(|(n, _)| (n < offset).then_some(n))
            .unwrap_or(0)
    }
    fn next_boundary(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(n, _)| (n > offset).then_some(n))
            .unwrap_or(self.content.len())
    }
    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = from_utf16(&self.content, range.start);
        let end = from_utf16(&self.content, range.end);
        start.min(end)..start.max(end)
    }
    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        to_utf16(&self.content, range.start)..to_utf16(&self.content, range.end)
    }
}

fn from_utf16(text: &str, offset: usize) -> usize {
    let mut count = 0;
    for (n, ch) in text.char_indices() {
        if count >= offset {
            return n;
        }
        count += ch.len_utf16();
    }
    text.len()
}
fn to_utf16(text: &str, offset: usize) -> usize {
    text.char_indices()
        .take_while(|(n, _)| *n < offset)
        .map(|(_, ch)| ch.len_utf16())
        .sum()
}

impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        *actual_range = Some(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected_range = self.range_from_utf16(&range);
        if let Some(document) = &mut self.rich {
            document.set_caret(self.selected_range.end);
        }
        self.selection_reversed = false;
        window.notify_text_selection_changed(&self.focus_handle);
        cx.notify();
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked_range = None;
        if let Some(before) = self.composition_before.take() {
            self.undo.push(before);
            self.redo.clear();
        }
        self.changed(window, cx);
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        if let Some(before) = self.composition_before.take() {
            self.undo.push(before);
            self.redo.clear();
        } else {
            self.record_undo();
        }
        let text = if self.multiline {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.replace(['\r', '\n'], " ")
        };
        if !self.replace_content(range.clone(), &text) {
            return;
        }
        let at = range.start + text.len();
        self.selected_range = at..at;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(window, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composition_before.is_none() {
            self.composition_before = Some(self.snapshot());
        }
        let range = range
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        if !self.replace_content(range.clone(), text) {
            return;
        }
        self.marked_range = (!text.is_empty()).then_some(range.start..range.start + text.len());
        self.selected_range =
            selection.map_or(range.start + text.len()..range.start + text.len(), |r| {
                let start = range.start + from_utf16(text, r.start);
                let end = range.start + from_utf16(text, r.end);
                start.min(end)..start.max(end)
            });
        self.selection_reversed = false;
        self.changed(window, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.selection_bounds_for_range(range, bounds, window, cx)
            .into_iter()
            .next()
    }
    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        self.rows
            .iter()
            .filter_map(|row| {
                if range.end < row.start || range.start > row.end {
                    return None;
                }
                let start = range.start.max(row.start) - row.start;
                let end = range.end.min(row.end) - row.start;
                let y = bounds.top() + row.top;
                Some(Bounds::from_corners(
                    point(
                        bounds.left()
                            + row.inset
                            + row.line.x_for_index(self.display_index(row, start)),
                        y,
                    ),
                    point(
                        bounds.left()
                            + row.inset
                            + row.line.x_for_index(self.display_index(row, end)),
                        y + row.height,
                    ),
                ))
            })
            .collect()
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(to_utf16(
            &self.content,
            self.index_for_mouse_position(point),
        ))
    }
}

struct TextElement {
    input: Entity<TextInput>,
}
struct PaintState {
    rows: Vec<Row>,
    selections: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
}

fn shape_input_rows(input: &TextInput, width: Pixels, window: &mut Window) -> Vec<Row> {
    let style = window.text_style();
    let font_size = input
        .typography
        .map(|(size, _, _)| crate::size_ui::pixels(size, window))
        .unwrap_or_else(|| style.font_size.to_pixels(window.rem_size()));
    let mut font = style.font();
    if let Some(family) = &input.family {
        font.family = family.clone();
    }
    if let Some(weight) = input.weight {
        font.weight = weight;
    }
    let empty = input.content.is_empty();
    let display = if empty {
        input.placeholder.to_string()
    } else if input.masked {
        "•".repeat(input.content.chars().count())
    } else {
        input.content.to_string()
    };
    let mut rows = Vec::new();
    let mut offset = 0;
    let mut top = px(0.);
    for hard_line in display.split('\n') {
        let paint = input.line_style(offset, hard_line, font.clone(), font_size, empty);
        let mut remaining = window.text_system().shape_line(
            SharedString::from(hard_line.to_owned()),
            paint.font_size,
            &paint.runs,
            None,
        );
        let mut start = offset;
        let width = (width - paint.inset).max(crate::size_ui::pixels(1., window));
        let mut marker = paint.marker;
        while input.multiline && remaining.width() > width && remaining.len() > 0 {
            let approximate = remaining.closest_index_for_x(width);
            let safe = remaining
                .text
                .grapheme_indices(true)
                .map(|(n, _)| n)
                .rfind(|n| *n > 0 && *n <= approximate && remaining.x_for_index(*n) <= width)
                .unwrap_or_else(|| {
                    remaining
                        .text
                        .graphemes(true)
                        .next()
                        .map_or(remaining.len(), str::len)
                });
            let cut = remaining.text[..safe]
                .char_indices()
                .rfind(|(_, c)| c.is_whitespace())
                .map(|(n, c)| n + c.len_utf8())
                .filter(|n| *n > 0)
                .unwrap_or(safe);
            let (line, suffix) = remaining.split_at(cut);
            rows.push(Row {
                start,
                end: start + cut,
                line,
                top,
                height: paint.height,
                inset: paint.inset,
                marker: marker.take(),
            });
            top += paint.height;
            start += cut;
            remaining = suffix;
        }
        let len = remaining.len();
        let inset = if input.centered {
            ((width - remaining.width()) / 2.).max(px(0.))
        } else {
            paint.inset
        };
        rows.push(Row {
            start,
            end: start + len,
            line: remaining,
            top,
            height: paint.height,
            inset,
            marker,
        });
        top += paint.height + paint.margin;
        offset += hard_line.len() + 1;
    }
    rows
}

impl Element for TextElement {
    type RequestLayoutState = ();
    type PrepaintState = PaintState;
    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let input = self.input.read(cx);
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = if input.rich.is_some() {
            input.content_height
        } else {
            input.line_height * input.row_count as f32
        }
        .into();
        if !input.multiline {
            style.min_size.width = input
                .rows
                .first()
                .map_or(px(0.), |row| {
                    row.line.width() + crate::size_ui::pixels(4., window)
                })
                .into();
        }
        if input.auto_height && input.rich.is_none() {
            style.size.height = gpui::Length::Auto;
            let entity = self.input.clone();
            return (
                window.request_measured_layout(style, move |known, available, window, cx| {
                    let width = known.width.unwrap_or(match available.width {
                        gpui::AvailableSpace::Definite(width) => width,
                        gpui::AvailableSpace::MinContent => crate::size_ui::pixels(1., window),
                        gpui::AvailableSpace::MaxContent => window.viewport_size().width,
                    });
                    let input = entity.read(cx);
                    let rows = shape_input_rows(input, width, window);
                    let height = rows
                        .last()
                        .map(|row| row.top + row.height)
                        .unwrap_or(input.line_height);
                    size(width, known.height.unwrap_or(height))
                }),
                (),
            );
        }
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> PaintState {
        let input = self.input.read(cx);
        let empty = input.content.is_empty();
        let mut rows = shape_input_rows(input, bounds.size.width, window);
        if input.masked && !empty {
            // Masks are single-line credentials; map the displayed bytes back to the actual field.
            if let Some(row) = rows.first_mut() {
                row.start = 0;
                row.end = input.content.len();
            }
        }
        let mut selections = Vec::new();
        let mut cursor = None;
        if !empty {
            for row in rows.iter() {
                let y = bounds.top() + row.top;
                let selection = &input.selected_range;
                if !selection.is_empty() && selection.start <= row.end && selection.end >= row.start
                {
                    let start = selection.start.max(row.start) - row.start;
                    let end = selection.end.min(row.end) - row.start;
                    let x0 = row.line.x_for_index(input.display_index(row, start));
                    let x1 = row.line.x_for_index(input.display_index(row, end));
                    selections.push(fill(
                        Bounds::new(
                            point(bounds.left() + row.inset + x0, y),
                            size(
                                (x1 - x0).max(crate::size_ui::pixels(2., window)),
                                row.height,
                            ),
                        ),
                        rgba(0xef784750),
                    ));
                }
                let at = input.cursor_offset();
                if selection.is_empty() && row.start <= at && at <= row.end {
                    let x = row
                        .line
                        .x_for_index(input.display_index(row, at - row.start));
                    cursor = Some(fill(
                        Bounds::new(
                            point(
                                bounds.left() + row.inset + x,
                                y + crate::size_ui::pixels(2., window),
                            ),
                            size(
                                crate::size_ui::pixels(1.5, window),
                                row.height - crate::size_ui::pixels(4., window),
                            ),
                        ),
                        rgb(input.text_color),
                    ));
                }
                if let Some(marked) = &input.marked_range
                    && marked.start <= row.end
                    && marked.end >= row.start
                {
                    let x0 = row.line.x_for_index(
                        input.display_index(row, marked.start.max(row.start) - row.start),
                    );
                    let x1 = row
                        .line
                        .x_for_index(input.display_index(row, marked.end.min(row.end) - row.start));
                    selections.push(fill(
                        Bounds::new(
                            point(
                                bounds.left() + row.inset + x0,
                                y + row.height - crate::size_ui::pixels(2., window),
                            ),
                            size(
                                (x1 - x0).max(crate::size_ui::pixels(1., window)),
                                crate::size_ui::pixels(1., window),
                            ),
                        ),
                        rgb(input.text_color),
                    ));
                }
            }
        } else {
            cursor = Some(fill(
                Bounds::new(
                    point(
                        bounds.left(),
                        bounds.top() + crate::size_ui::pixels(2., window),
                    ),
                    size(
                        crate::size_ui::pixels(1.5, window),
                        input.line_height - crate::size_ui::pixels(4., window),
                    ),
                ),
                rgb(input.text_color),
            ));
        }
        PaintState {
            rows,
            selections,
            cursor,
        }
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut PaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let input = self.input.read(cx);
        let focus = input.focus_handle.clone();
        let muted_color = input.muted_color;
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.input.clone()),
            cx,
        );
        for selection in state.selections.drain(..) {
            window.paint_quad(selection);
        }
        for row in state.rows.iter() {
            if let Some(marker) = &row.marker {
                let marker = window.text_system().shape_line(
                    SharedString::from(marker.clone()),
                    crate::size_ui::pixels(14., window),
                    &[TextRun {
                        len: marker.len(),
                        font: window.text_style().font(),
                        color: rgb(muted_color).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                let _ = marker.paint(
                    point(
                        bounds.left() + row.inset - crate::size_ui::pixels(24., window),
                        bounds.top() + row.top,
                    ),
                    row.height,
                    gpui::TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            if let Err(error) = row.line.paint(
                point(bounds.left() + row.inset, bounds.top() + row.top),
                row.height,
                gpui::TextAlign::Left,
                None,
                window,
                cx,
            ) {
                eprintln!("Input text paint: {error}");
            }
        }
        if focus.is_focused(window)
            && let Some(cursor) = state.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let rows = std::mem::take(&mut state.rows);
        self.input.update(cx, |input, cx| {
            if input.row_count != rows.len() {
                input.row_count = rows.len();
                cx.notify();
            }
            let content_height = rows
                .last()
                .map(|row| row.top + row.height)
                .unwrap_or(input.line_height);
            if input.content_height != content_height {
                input.content_height = content_height;
                cx.notify();
            }
            input.rows = rows;
            input.last_bounds = Some(bounds);
            if input.scroll_to_caret && input.scroll.bounds().size.height > px(0.) {
                input.scroll_to_caret = false;
                if let Some((row, x)) = input.cursor_row_x() {
                    let viewport = input.scroll.bounds().size;
                    let y = input.rows[row].top;
                    let height = input.rows[row].height;
                    let mut offset = input.scroll.offset();
                    if y < -offset.y {
                        offset.y = -y;
                    }
                    if y + height > viewport.height - offset.y {
                        offset.y = viewport.height - y - height;
                    }
                    if !input.multiline {
                        if x < -offset.x {
                            offset.x = -x;
                        }
                        if x + crate::size_ui::pixels(3., window) > viewport.width - offset.x {
                            offset.x = viewport.width - x - crate::size_ui::pixels(3., window);
                        }
                    }
                    if offset != input.scroll.offset() {
                        input.scroll.set_offset(offset);
                        cx.notify();
                    }
                }
            }
        });
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (font_size, line_height, mono) = self.typography.unwrap_or((15., 24., false));
        let next = crate::size_ui::pixels(line_height, window);
        if self.line_height != next {
            let ratio = f32::from(next) / f32::from(self.line_height);
            self.scroll.set_offset(self.scroll.offset() * ratio);
            self.content_height *= ratio;
            self.line_height = next;
        }
        div()
            .id("input")
            .w_full()
            .h_full()
            .when(self.auto_height, |s| s.h_auto().min_h(design(line_height)))
            .min_w_0()
            .key_context("ScoriaInput")
            .track_focus(&self.focus_handle)
            .tab_stop(true)
            .role(Role::TextInput)
            .aria_label(self.placeholder.clone())
            .cursor(CursorStyle::IBeam)
            .text_size(design(font_size))
            .when_some(self.weight, |s, weight| s.font_weight(weight))
            .when(mono && self.family.is_none(), |s| {
                s.font_family("monospace")
            })
            .when_some(self.family.clone(), |s, family| s.font_family(family))
            .line_height(self.line_height)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::document_home))
            .on_action(cx.listener(Self::document_end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(|input, _: &RichBold, window, cx| {
                input.format_shortcut(scoria::note_edit::InlineFormat::Bold, window, cx)
            }))
            .on_action(cx.listener(|input, _: &RichItalic, window, cx| {
                input.format_shortcut(scoria::note_edit::InlineFormat::Italic, window, cx)
            }))
            .on_action(cx.listener(|input, _: &RichUnderline, window, cx| {
                input.format_shortcut(scoria::note_edit::InlineFormat::Underline, window, cx)
            }))
            .on_action(cx.listener(Self::enter))
            .on_action(cx.listener(Self::newline))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .when(!self.auto_height, |s| {
                s.max_h(design(if self.rich.is_some() {
                    520.
                } else if self.multiline {
                    240.
                } else {
                    30.
                }))
            })
            .when_some(self.maximum_height, |s, height| s.max_h(design(height)))
            .overflow_y_scroll()
            .overflow_x_scroll()
            .track_scroll(&self.scroll)
            .child(TextElement { input: cx.entity() })
    }
}
impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_native_offsets_are_utf16_and_clamped() {
        let text = "e🙂漢\ne\u{301}";
        assert_eq!(from_utf16(text, 1), 1);
        assert_eq!(from_utf16(text, 3), 5);
        assert_eq!(from_utf16(text, 999), text.len());
        assert_eq!(to_utf16(text, 5), 3);
        assert_eq!(to_utf16(text, text.len()), 7);
    }
}
