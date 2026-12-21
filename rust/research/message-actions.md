# Message edit, regenerate and fork (in progress)

Source ownership: `src/chat/chat.js:4034–4183` (toolbar, eligibility,
prompt reconstruction and resend/editor), `4271–4320` (fork point and marker),
`src/ui/library.js:560–615` (persistent fork, notes/mini/record, pictures,
password and model/session inheritance).

The edit/regeneration core is wired into native message controls and a
selected-text inline editor. Planning preserves timestamp and unknown/native metadata, reconstructs images
from embedded saved bytes, refuses nonimage files, and does not reopen paths.
Blank or unchanged edits cancel. Plans bind to the expected original entry;
changed history is rejected before truncation. Editors are stored per
`(chat id, message index)` with unique input keys, so several chats can keep an
unsaved editor open at once; SaveEdit/CancelEdit carry the message index. The
UI checks busy/routine/read-only/protection/provider readiness before applying a
plan through the existing send pipeline. Resend preserves the unsent composer
draft and attachments. Relock/Close/clear removes only active-chat editor state,
and fork/new-chat guards ignore editors in other chats. Returning to a chat
focuses its existing editor; cancelling one leaves other editors open. No
additional user entry is appended for a resend.

The actual original regeneration methods have a proven indexing defect.
For `[user, assistant]`, `regenerable` starts at the assistant's index, tests
the *previous* entry for the user role but subsequently reads the *current*
entry. It returns no regenerate markup. Calling `regenerate` directly selects
the assistant as the question and builds a prompt from the response. The
native correction selects the preceding actual user and never reinterprets
assistant/tool output as a user request.

This finding was checked beyond a helper call:

- Reloaded `restoredMessage` assigns the actual assistant entry to `el.__entry`
  and passes that same entry to the toolbar; live `openPart` and `showTools`
  also preserve that identity. No turn-start index is passed.
- `scripts/record-message-actions-dom.cjs` runs the actual Electron renderer
  in a disposable profile with external requests blocked. Plain/image/file
  fixtures each render the assistant at identity index 1 with zero regenerate
  buttons. The actual `chat.regenerate(el)` is invoked with its provider
  dispatch intercepted; all select index 1, role assistant, response text.
- `visual/baseline-message-actions/report.json` retains those observations;
  the public screenshot shows the real original DOM. Plain/image questions
  expose edit; file questions do not.
- `scripts/record-message-actions.cjs` evaluates actual original prompt
  reconstruction for text, embedded images, explicit/fallback URLs and files.
  `tests/message_edit.rs` compares that behavior and separately tests the
  deliberate preceding-user correction and loss-prevention guards (seven tests).

`scripts/smoke-native-message-edit.py` records 40 physical checks in
`visual/native/message-edit-smoke/report.json`, including original question
selection/tail truncation, selected-text editing, Cancel/blank/unchanged
preservation, metadata/timestamps, unsent drafts, held-response busy ownership,
original-WebCrypto protected edits and relock cleanup, file eligibility,
source-format saved images with missing original paths, and a read-only profile
that rejects both actions without changing any stored byte or making a call.
`smoke-native-multi-chat-edit.py` records 12 physical checks in
`visual/native/multi-chat-edit-smoke/report.json`: two chats keep separate
unsaved editors open across sidebar switches, one cancel leaves the other open,
neither pending edit is saved, and each chat restores its original message.

Missing provider/model/credentials and empty/invalid HTTP addresses reject both
regeneration and editing before cutting history, leave the token count and
unsent draft intact, and make no provider request. Required API credentials
are checked again after the OS lookup, so an absent entry cannot pass readiness.
The same HTTP endpoint parser used by the transport validates configuration
without making a request. Held-response evidence also checks that the retained
history token estimate is reset before the response arrives, matching source
`resendFrom`, and a busy retry leaves that persisted history byte-identical.
Settings and the chat menu are also tested over the previously located Edit
and Regenerate button coordinates: clicking through the cover opens no editor,
makes no request and changes no history. The independent
`smoke-native-message-occlusion.py` report repeats those two regressions plus
two Settings visibility assertions. It inspects before dismissal and after
closing a still-visible cover once; a second Escape cannot hide an accidental
editor and falsely satisfy the test.
Requests go only to an owned local Responses peer. The report pins its binary
hash; isolated X11/software rendering does not use the host GPU or desktop.
The source screenshot harness waits for the real splash and tour to finish,
then asserts the actual original editor has focus and the whole question selected.
`visual/message-edit-comparison/index.html` compares observed initial controls
and editor screens, with differing histories/styling explicitly labelled.

This source defect is an explicit behavior correction, not a parity waiver.
Fork is pending;
it must copy picture bytes and side stores, preserve sealed data/password and
shared workspace/session metadata, and publish a complete fork without
silently falling back to an empty/plain conversation.
