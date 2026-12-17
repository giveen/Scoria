# Imported attachment request history

Electron prepares a user's text, image bytes and file context through
`src/chat/chat-helpers.js:userContent`, then saves display cards through `slim`.
Those cards intentionally omit payloads. In particular, a pasted card retains
only its preview/line count, and a video's `video` field is an object rather than
the native attachment structure's boolean. The source `flat` history sends the
saved `entry.content ?? entry.text` unchanged.

Native request preparation now treats that serialized content as authoritative.
It does not deserialize slim cards as native attachment payloads, substitute a
filename-only placeholder, or reopen a path that may have disappeared. Cached
block arrays and cached content strings differing from the display prompt remain
unchanged, even when a richer card happens to retain payload metadata.

Genuine native payloads are materialized from their cached bytes when an entry
still holds raw text. A checked common provider boundary covers the CLI adapters
as well as HTTP, and direct Responses/Anthropic converters use the same helper.
Preparation removes UI-only attachment metadata on a wire clone; original saved
entries remain byte-equivalent. Preparing a wire message again adds no duplicate
attachment content.

Settings pictures are prepended after the first native attachment message has
been materialized, preserving both picture sets and their ordering. Invalid
native payloads remain errors at the provider boundary, including after context
decoration. Antigravity's source side-job no-op still returns without processing
attachments or launching the CLI.

The request-wide native PDF page budget now matches the source's 16 pages across
documents. The separate per-document scan extraction limit remains 12, as in
`desktop/pdf.js:SHOW.scan`.

Validation uses unchanged actual source `userContent → slim → flat`, followed by
the actual OpenAI and Anthropic converters, for seven text/image/pasted/PDF/video/
mixed/unknown-file cases. Direct converter and owned loopback comparisons preserve
the cached content after all source paths are absent. Other checks cover rich
cards, original-entry immutability, repeat preparation, settings-picture prefix,
malformed native validation and the multi-PDF budget. Owned Copilot/Antigravity
fixtures verify that their real native process boundaries receive the cached
image bytes and file text. No real vendor, CLI account or missing file is read.

Five new tests and the related provider/context regressions pass; the combined
scope contains 78 tests, with all-target Clippy clean. This unit changes request
history preparation, not editor or photo-viewer presentation.
