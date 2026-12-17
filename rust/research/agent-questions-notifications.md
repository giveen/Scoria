# Native ask_user dispatch and Notification hooks

The native agent loop advertises the recorded original ask_user schema and
intercepts that tool before approval and ordinary tool execution. Source
`Chat.useAsk` in `src/chat/chat.js` and the original AskDeck functions are the
oracle. ask_user remains exempt from per-tool Rules hooks, while its completed
call remains part of the existing PostToolBatch contract.

`AgentContext.questions` is an optional application-owned `QuestionHandler`.
`QuestionRequest` owns clean questions and borrows the current cancellation
flag for the synchronous call on the existing off-UI agent worker. The handler
closure captures the application's validated chat/turn owner and the same
cancel Arc. It must poll cancellation while waiting, and release/reap all
work before returning. It may neither detach a thread/future nor retain the
borrowed request. Main UI can clone the questions into its owned event channel;
side/helper contexts without support leave the handler absent. No timer limits
how long a user may take to answer.

Invalid questions return the original bad-shape error before invoking a handler.
An absent handler returns the original side error. A handler interruption is
returned verbatim as model tool text. Completed answers are count/index-checked
before formatting or constructing records. Success stores the Source
`Vec<Record>` in app-only `tool.nativeAsked`, with the exact report as tool
content. Empty/skipped answers are successful and get the Source skipped record.
Callback error, malformed answers or interruption do not create nativeAsked.
Cancellation is checked both before and after the handler: a late answer never
persists a record or starts a followup model call. Provider wire conversion
omits nativeAsked, as it omits other app metadata.

The current agent has no interjection/queued-user-message pipeline. A later
live queue integration must preserve Source preflight order: bad questions,
queued new message, unavailable composer. A new message interrupting a displayed
question uses the actual ASK.message string; stop uses TOOL_NOTES.cancelled.
The application callback owns those channel/owner checks. This backend does
not supply an automatic skip callback or pretend that a card was displayed.

Notification rules are independent of OS toast delivery. `LoopRules::notice`
starts an app-owned retained Runtime event and ignores scheduling failure,
matching Source `ruleNotice(...).catch`. It carries notification_type/message
at the top level and extra.message, extra.notification_type and title Scoria.
Only eligible app-owned RuleContext runs it; absence/ineligible/plain contexts
do nothing. The existing runtime retains jobs through normal turn completion
and cancels/joins them on shutdown.

The loop starts permission_prompt before publishing the approval event and
waiting. Its message uses the same localized fallback title as the native
approval card; explicit model-written purposes and MCP titles remain plain
text, even when they happen to equal a translation key. agent_needs_input is
started after valid/supported questions and before the question handler waits.
agent_completed starts only for a successful, uncancelled, nonquiet, nonempty
final response without a rule-stop marker or a Source finish note (length,
content_filter or insufficient_system_resource). Its message is the first 400
UTF-16 units, retaining the longest valid Rust prefix at an unpaired-surrogate
boundary, the same explicitly documented representational limitation as the
other Source text ports. `AgentContext.quiet` is set by the application only.

Focused tests reuse the established owned loopback model and Rules fixtures.
They invoke actual Source useAsk/ruleNotice functions, compare exact reports,
records and notification facts, assert schema advertising, absence of question
approvals/per-tool hooks and metadata on the provider wire, and reject malformed
callback records. A real channel-wait cancellation test joins its owned
cancelling thread and proves no followup model request or completion notice.
Notification cases cover French fallback titles versus literal purposes, all
three noted finish reasons, empty/quiet/ineligible responses, provider failure
and explicit Rules stop. No accounts, external services, user files or real
inference are used; tool writes stay inside the established temporary workspace.

The native AskDeck now uses its own text input and a chat/turn-bound reply
channel on the existing model worker. It supports numeric single picks,
multi-select, own words, Back, Skip, Enter and cancellation, preserves earlier
answers, and renders both nativeAsked and imported Source asked-role records.
Settings coverage, protected persistence, restart and application quit are
exercised by the owned native GUI fixture. Quit synchronously cancels the waiter;
late or stale owners cannot answer a replacement turn. Quick has its own visible
End control in the card. There is no automatic skip handler.

Owner cleanup is also checked before rendering: an old stream poller takes only
a pending request with the same Arc identity. A valid new request can replace an
invalid old pending slot before the next render; an invalid incoming owner never
clears the current slot. Two deterministic binary regressions exercise the
same production cancellation/admission helpers and verify the new reply channel
remains untouched by the old owner.

The paired Source/native captures are listed in
`../visual/ask-comparison/manifest.json`. Source geometry, original glyphs,
recommended badge, option spacing, input behavior and staggered row reveal are
ported. The rotating outgoing card and animated whole-card height interpolation
remain a rendering gap: GPUI Div does not expose an arbitrary group transform.
The gallery also records broader transcript/sidebar differences; these captures
do not establish full application visual parity. Helpers/subagents and queued
user-message interruption remain separate backend work.

A parallel Notification regression exposed a separate native application/json
compatibility bug: the served transport applied the Source SSE-only unknown
finish-reason normalization to legacy JSON responses. A JSON response with
insufficient_system_resource became stop and incorrectly produced a completion
notice. The JSON boundary now retains the actual reason and legacy refusal tool
suppression. Actual fragmented HTTP tests cover content, reasoning, usage,
cached/written tokens and all finish reasons. The actual Source SSE oracle still
normalizes its unknown reason to stop, including a separate final usage event.
Thirty complete parallel agent_rules process runs (870 tests) passed after the
fix; exact Notification count/order assertions remain intact.

The worker run passed 36/36 checks with no error on binary SHA-256
`d134ed672aba298f260dc8ee37631ebaff57db2390d348dfeadbc34c79add1bf`.
It covers actual password protection/unlock/relock, ciphertext without answer
metadata in plaintext, imported Source records, application Quit during the
wait, Settings occlusion/focus restoration, sorted multi-select, numeric input,
Back preservation, explicit Skip, Stop and stale-click rejection. Seven paired
1280×840 Source/native captures record the same question fixture. The native
single card now starts at y=485 and ends at y=816, matching the Source frame.
Focused final tests pass: agent 8, compaction 5, agent_rules 29, ask_user 4,
commands_agent 9; served transport 7. Current all-target Clippy and Windows GNU
all-target check pass (Windows retains the pre-existing manifest warning about
sysinfo). All GUI and network work uses disposable profiles and owned loopback
peers; no account or model service was contacted.

Independent review found and corrected two request-ownership races. A stale
poller cancels only its own pending card, leaving a replacement owner's reply,
input and focus untouched. Valid current arrivals clear an invalid older slot
before admission; invalid/stale arrivals and duplicate valid arrivals preserve
the current card. Two deterministic ownership tests exercise those cases.

The isolated review snapshot passed the full Rust suite, all-target Clippy,
formatting and Windows GNU compilation. Its binary
`0bc78c7da99372ff087d1677eccbaf6c2b13b336afc1df7b15ba9274e4fe1c0f`
also passed all 36 physical checks. The retained `ask-checkpoint` report and
seven-pair gallery identify this exact snapshot. Two added original captures
exercise actual `AskRecord.build` through `Chat.entryView`, including multi and
skipped records. The record pills still have visible typography/baseline
differences, including the Source header's 0.05em tracking; the original browser
font probe records NotoSans-Regular for its 540-weight answer text. These
presentation differences remain follow-up work rather than a parity claim.

The subsequent answer-record review replaces layout-consuming borders with
the original inset 1px rims and aligns the name/answer by their baseline.
Skipped-record tooltips now omit empty fields, as the original does.
The isolated build over `5dd7964` has SHA-256
`6043f5b97192b3b07ac720b3ffc80a82a2269f0123050ae882855d87cccec79c`;
all 36 physical question checks passed, as did all-target Clippy, formatting
and Windows GNU binary checking. The seven-pair gallery now references
`ask-record-rims` and retains raw full-frame images. Header letter spacing and
the original browser's regular answer face remain open; neither is hidden by
the corrected pill geometry.
