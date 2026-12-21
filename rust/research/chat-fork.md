# Native message and whole-chat forks

`chat_fork.rs` follows `Chat.forkAt`/`Chat.fork` and `Library.fork` in the
original source. A user-message fork takes prior history and returns the
entire original question as a composer prompt. An assistant-message fork
takes its whole turn through the next question boundary. A trailing fork
marker is replaced. Retained entries are deep copies marked `forked`, with
opaque attachments/native blocks left intact. The new marker keeps the
original source name, including an empty source name; the copied record uses
the current persisted language's `chat.new` fallback when needed.

The record retains the source folder/space, cache session, model/effort/speed
and comparison-model fields. Native provider/mode selection is preserved.
Active remote provider session IDs and browser ownership are deliberately
not inherited: resuming an existing remote session could include messages
after the fork boundary. Conversation and side-store unknown fields are
preserved. Notes, mini chat and record stores follow source eligibility;
mini entries are marked `forked`. A pending user prompt is saved as a draft
with source-compatible `text` and an additive `nativeForkPrompt` snapshot,
including image-only prompts and attachment/native metadata. Protected
snapshots are sealed. Original Electron ignores the extra field and reads
the same text. The complete prompt is also returned for live restoration;
navigation/relock during delayed completion therefore cannot drop attachments.
The native UI keeps that snapshot until a successful submitted-history save,
so closing/relocking/restarting does not discard the question's cached files.
Acknowledgment checks the exact saved revision, retains unknown draft fields,
and restores the snapshot if a save reports an error after committing. A
persisted submission marker prevents replay if cleanup fails after history
was saved. Explicit image removal updates only the owned snapshot, checks
the expected original entry, and preserves text/unknown draft fields.

A protected fork verifies the supplied key against the source title and
picture-key envelope. Every copied body and draft is sealed with that same
password key. The title is newly sealed; picture-key envelope and picture
file bytes stay identical. Referenced `ogpic://chat/<source>/...` addresses
in content, multi responses, pending user image parts and native generated
image metadata are rewritten to the fork ID. Opaque signed provider parts
are preserved. Native generated-image supplemental user entries stay within
their assistant turn instead of cutting the turn at that internal entry. Picture files
are independent copies, so deleting source media leaves the fork whole.
Profile/picture directories, file names and regular-file types are checked;
symlinks are rejected and file descriptors use no-follow/reparse-point flags.
Missing source media and missing referenced files fail before publication.

The production wrapper holds the existing Store transaction. The index is
published only after the fresh fork's stores and copied media are complete.
Failures remove only that fresh ID's data. An index error is checked for a
possible durable publication before cleanup. If removing a published index
entry itself fails, the complete fork data is retained and the error says
so; deleting its backing stores would leave a broken published chat. This
is an explicit failure result, not a claim that rollback always succeeds.
Source records/stores are never rewritten by the fork core, and a changed
source record/protection state is rejected.

Twenty core tests pass, including evaluation of the actual
original `Library.fork` method, opaque data retention, encrypted media-key
recovery/decryption, injected failures before and after each store/index
write, persistent index rollback failure, locked/wrong-key/corrupt-side-data
rejection, missing/symlink media, stale records, empty-title localization,
comparison-response preservation/media rewriting, sealed image-only pending prompts, draft-publication rollback, acknowledgment
save failure before/after commit, unknown draft fields and stale/locked drafts.
The real Store transaction wrapper is exercised for protected/plain creation,
pending snapshot updates, stale-write refusal and acknowledgment. Seven prompt
tests cover cached file/video metadata, opaque provider blocks, adding files,
image removal without losing PDF pages, and ambiguous edits. One evaluates the
actual original `userContent`/`slim` helpers in 18 cases covering agent on/off,
plain/images/image-only, files, PDFs, video and a caption equal to its image label.
No original source path is reopened when editing or submitting cached content.

The toolbar exposes per-message forks and the chat menu exposes whole-chat
forks. The background transaction never mutates the source history. Completion
opens the new branch only when its original owner remains active, idle,
without an editor/approval/routine, and still has the same protection state.
Otherwise the published branch stays available in the list. Protected keys
transfer only from the still-unlocked owner. Read-only, locked, busy, temporary
and Quick owners cannot publish a fork through these actions. Message editors are
now per chat: an open edit in another chat does not block forking the active
chat; only an edit in the active chat is checked. The fork row uses the Source
10 + depth·16 padding, centered 14px fork glyph and active-row glyph color.

`smoke-native-forks.py` exercises the real native UI against private source-format
stores, original WebCrypto envelopes, actual password dialogs and an owned
loopback provider. The source capture route `--fork-screens` invokes actual
`Chat.forkAt`/`Library.fork`; `visual/fork-comparison/index.html` compares three
observed screens. Native user forks additionally retain cached documents/video
metadata; the original restores only text and embedded image files. Styling,
date headers, image size and branch-list tree presentation still differ visibly. Full source
branch grouping/indentation remains a required follow-up; no full visual parity
is claimed by this behavior unit.

The gallery uses an image-only Markdown paragraph, matching the original
generated-picture format. It exposed a separate renderer difference:
`markdown.js:303–335` treats mixed text/image paragraphs as text/alt text,
while the earlier native renderer extracted every image tag and duplicated
its Markdown placeholder. That difference was addressed independently by
the media-only parser and inline-alt commits `0674b8f` and `3e93a0f`;
changing the fixture was not treated as a parity waiver.

Validation: 27 Rust tests pass (20 fork core and 7 prompt tests, including 18
actual original cached-body cases). The final native report passes 38 physical
checks with no errors on pinned SHA-256
`b16c020580d0b20e2ed39e4557d0e949bc7f10947f42a6b5853b099967e5d592`.
It verifies decoded image thumbnails and viewer navigation/removal, protected
pending-prompt restart/unlock, original-WebCrypto interoperability, independently
copied OGPS1 pictures after deleting their original owned fixture file, cached
file/video/provider metadata, full-chat/menu and busy safeguards, and ambiguous
edit rejection without a request or history mutation. Editor readiness/CRUD
regression passes 40 checks on pinned SHA-256
`d0039568e0c5fb3203f75280e1d98fa1446253ffade18086dbaad0b36ca282fd`
after the shared missing-provider model-routing guard was restored. The binaries
were pinned independently while concurrent model/renderer work was in flight.
All-target Clippy passes with warnings denied.
