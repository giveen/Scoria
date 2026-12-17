# Native rich Notes preservation and checklists

This is a bounded part of Notes parity. Native selection-aware editing is available
through Format, with inline styles, five source colour choices, all eight paragraph
styles, checklist controls, native shortcuts, Unicode IME handling and rich undo/redo.
The original toolbar layout, paste conversion and complete interaction parity remain
open. The plain editor remains an explicit fallback whose first actual text change
removes the stored formatting.

The native document uses the original tag vocabulary and aliases, tone whitelist,
checklist class/state, HTML attribute stripping, zero-width-space behavior, legacy
paragraph conversion, 60,000 UTF-16-unit HTML ceiling and original `textOf` projection.
`scraper` supplies a browser-grade HTML5 parser; an arena stores the resulting safe
nodes. Parsing, serialization, extraction and drop do not recursively traverse Rust
objects. Native rendering never creates a web view, executes markup or loads its URLs.

Stored rich notes open as a native formatted page. Gallery previews show the page's
title/headings/styles. Checkbox activation rewrites only the selected item's state,
then saves compatible HTML and text using the existing encryption-aware note store.
Opening/rendering, restarting or entering the plain editor without typing retains the
stored HTML. A protected note's checkbox saves remain sealed and readable by the
original WebCrypto implementation.

Verification:

- `cargo +1.100.1 test --manifest-path rust/app/Cargo.toml --test note_document`:
  four tests, including fourteen cases invoking the actual original DOM helpers in
  an isolated owned Chrome, plus rich mutation, Unicode styles and deep inert markup.
- `python3 rust/scripts/smoke-native-notes-rich.py`: thirteen physical checks covering
  preservation, native checkbox changes/restart, the explicit plain-edit consequence,
  original encrypted input, original WebCrypto reading native saves, absence of clear
  rich-note bytes and loss of unlock keys on process restart.
- `rust/visual/notes-rich-comparison/index.html`: three actual original/native pairs
  for the gallery, open page and ticked checklist. Each native report pins its binary.

The next editor unit adds `note_edit::EditDocument` and an optional rich model to
`TextInput`. Existing plain fields retain their original path. Snapshots retain rich
structure and selection; native UTF-16 IME ranges map through the existing UTF-8
offset helpers. Titles, headings, mono blocks and list insets carry per-row metrics
through selection rectangles, caret placement, pointer hit tests and scrolling.
Undo to the initial unmodified document requests a save while retaining its exact
original HTML. Merely opening Format again preserves the current selection/history.

- `input/rich_tests.rs`: four passing tests through actual GPUI `EntityInputHandler`
  methods and pure `TestAppContext` windows, covering plain/rich marked composition,
  UTF-16 CJK/emoji/combining selections, style/history preservation and variable-row
  selection/pointer geometry. GPUI's dev-only test-support dependency resolved with
  published proptest 1.12.0 after refreshing its stale registry cache; no dependency
  constraint was loosened. These tests do not exercise a real desktop IME service.
- `tests/note_edit.rs`: seven model tests, including eight native-browser `execCommand`
  reference cases for selected inline formatting, plus nested lists, quoted lists,
  original HTML preservation, cross-block editing and Enter/Shift-Enter semantics.
- `native/note-editor-smoke/report.json`: twenty-one physical checks for selected bold/
  italic and keyboard underline, preserved undo/redo/selection, initial-state undo,
  native Unicode clipboard paste, grapheme deletion/restoration, title Enter versus
  soft breaks, restart and native rendering, plus encrypted formatting/undo readable
  by original WebCrypto and unlock-key loss on process restart. Reports copied alongside it record plain
  field, agent, locale and encrypted-note regressions with their own binary hashes.
- `visual/note-editor-comparison/index.html`: the original editable page versus the
  native Format view. The native toolbar uses visible rows instead of the source's
  style/selection menus; the paired gallery explicitly shows this remaining gap.

Visible gaps include toolbar/date placement,
glass, note-page selection, transitions and exact spacing. The rich page and checklist
capture is a stored-note fixture; it does not establish any model/notepad agent tool
integration. As with other native Rust strings, a lone UTF-16 surrogate cannot be
represented; the HTML ceiling retains the valid prefix when it would bisect a pair.
No behavior difference has been waived or registry obligation attested.
