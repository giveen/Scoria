# Markdown photo promotion

The viewer now follows the original media-only paragraph rule. An image written
inside prose, inline code, a heading, a quote or a mixed list no longer creates an
extra photo viewer below the message. An image alone on a line remains visible
even immediately after prose. Lists made entirely of pictures/videos become media;
ordinary links prevent that promotion. Source token rules preserve raw captions,
linked-picture attribution, URL case, one-level parentheses and quoted titles.
Only HTTP(S) and owned `ogpic://chat/` addresses qualify in Markdown. Attached
data images retain their separate supported attachment path.

`tests/photo_markdown.rs` compares 40 complete inputs against the unchanged
`src/blocks/markdown.js` renderer through `tests/support/photo_markdown.cjs`.
The original renderer produces each expected media record; the test does not
reimplement its classifier. Code highlighting, translated labels and math drawing
are inert dependencies in that oracle because their HTML is not media metadata.
The existing eight photo ownership/geometry/decoding tests remain green.

Inline image alternatives now render as linked captions, matching the original
renderer, instead of adding a synthetic `[Image: ...] (URL)` label. Fourteen
original-renderer cases cover Unicode captions, HTTP query strings, mail links,
and rejected JavaScript/file/data/owned-picture link targets. All twelve native
Markdown tests pass, including the existing safe-link checks.

The native viewer still deduplicates image URLs across a message; the original
renderer can put the same URL in several independent stacks. This unit does not
establish full Markdown parser parity: source custom block classification, live
partial-media holding, unusual inline parsing, mixed picture/video layout,
stack placement inside the transcript and interactive media remain required work.
It also does not replace earlier screenshots with evidence from a different
binary; comparison reports retain their original recorded hashes.
