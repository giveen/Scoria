# Native rich Notes preservation and checklists

This is a bounded part of Notes parity. Selection-aware rich editing and the original
format/style toolbar remain open; the plain editor is an explicit fallback whose first
actual text change removes the stored formatting.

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

Visible gaps include selection-aware editing/formatting, toolbar/date placement,
glass, note-page selection, transitions and exact spacing. The rich page and checklist
capture is a stored-note fixture; it does not establish any model/notepad agent tool
integration. As with other native Rust strings, a lone UTF-16 surrogate cannot be
represented; the HTML ceiling retains the valid prefix when it would bisect a pair.
No behavior difference has been waived or registry obligation attested.
