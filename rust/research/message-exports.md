# Message and chat export

The original export implementation is `src/chat/chat.js:4187–4236`, the
message Download toolbar at `4042`, the chat-list export menu, and native
save handlers in `desktop/main.js:285–307`. These are present in the source;
older audit notes that describe export as absent are stale.

The native port adds message Markdown download and active-chat Markdown,
HTML and PDF actions. The transcript uses the original labels in all seven
locales, user `text` fallback rules, assistant step content and tool-call
names, and the compaction marker. Tool-result bodies, compaction summaries,
attachments and native provider blocks are excluded from the transcript in
the same way as the original, and remain untouched in the stored chat.
Native assistant/tool ledger entries are assembled into the original
assistant-part shape for export. Downloading any assistant chunk exports that
complete part, stopping at a user or compaction boundary.

Exports snapshot the current active conversation and clear unlocked title.
Locked protected chats cannot export. The native save picker runs before
any PDF process or temporary clear-text output is created; cancellation
produces neither. Writes use a private sibling temporary file, sync and
rename, preserving existing output on failure. A partial-write failure test
checks cleanup. Selected existing permissions are retained, read-only and
nonregular destinations are rejected. The original writes directly to the
selected file; atomic replacement is an intentional failure-safety improvement.

PDF generation prints escaped original transcript HTML through an owned,
sandboxed Chromium process in a fresh private profile, with software
rendering and all network resource requests blocked. Profile teardown runs
on success and error. The browser process registry covers all app-owned
Chrome children, uses weak process handles, serializes launches against app
shutdown, and kills/reaps without waiting for the CDP mutex. A real-process
test blocks a CDP evaluation, shuts down two owned browsers, rejects a late
launch, and verifies an unrelated child process survives. No system process
scan or user's Chrome profile is involved. The app quit hook closes the
registry synchronously and performs termination off the UI thread.

Evidence:

- `tests/chat_export.rs`: five integration tests, including evaluation of
  the actual original transcript/export methods, original locale dictionaries,
  malformed source cases, ledger preservation, real Chromium PDF output,
  error cleanup and the independent process-shutdown test.
- `chat_export.rs` unit: injected partial write preserves existing output
  and removes temporary clear-text data.
- Four existing Browser integration tests pass after process ownership changes.
- `visual/native/message-export-smoke/report.json`: 13 physical checks using
  real GTK save dialogs, isolated D-Bus/X11/home/cache, original WebCrypto
  fixture, no provider calls. The report records the pinned binary hash.
- `visual/baseline-exports`: actual original renderer/menu screenshots and
  transcript/HTML/PDF generated with original methods and print options.
- `visual/message-export-comparison/index.html`: source/native controls,
  menu and printed page. The comparison script requires byte-identical
  original/native Markdown and HTML; pixel differences are observations.

Remaining scope is explicit: the GPUI public save API supplies destination
and suggested name but does not expose the original Markdown/HTML/PDF file
filters. Native menus/action-row appearance differs and native assistant
ledger rows remain visually separate. The original chat-list can export a
nonactive stored chat; this slice exposes active-chat exports. Copy's original
turn semantics, fork, regenerate, edit, delete and branch actions require
separate work. This evidence does not establish full conversation-action or
whole-application parity, nor native Windows/macOS picker validation.
