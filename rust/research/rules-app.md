# Profile-owned Rules integration

The native app now supplies the shared Rules runtime to ordinary agent turns,
including fork/startup source, language, effort, the turn cancellation token and
a tool-free model prompt callback. Explicit disposable profiles use their own
`home/Scoria` Rules directory and never import host hooks. App shutdown closes
admission before awaiting owned events and effects.

Rule-forced approval cards identify the asking rule, omit persistent grants and
remain pending when the permission mode changes. The normal approval owner and
cancellation checks still apply. Session/prompt transformations update the
canonical saved user message as well as wire history, retaining attachments and
unknown metadata. A blocked prompt removes the pending user. Quiet activity text
is derived transiently; raw Fired metadata is not saved. An explicit stopped
reason is saved separately from model content and rendered as an app note.

The completion callback owns a named provider thread. Cancellation/drop signals
the worker and joins it; callback futures must be polled and dropped off the UI
executor. Hook requests clear tools and CLI conversation handles and use the
Source 400-token answer limit. Rule authoring uses its separate 1,200-token limit.
ChatGPT credential acquisition runs inside that owned thread, outside the Rules
Tokio executor.

Verification includes 816 actual Source activity/dedup comparisons, a loopback
request checking the tool-free 400-token body and a pending-loopback cancellation
test requiring the socket worker to close before completion is dropped. The
native GUI fixture `rust/scripts/smoke-native-rules.py` exercises canonical prompt
notes, denied effects and rule-forced approval through real controls, using only
a disposable profile, private software display and loopback model peer.

This unit does not establish full Rules parity. The complete editor, plan/helper
events, CLI-adapter hooks, pre-turn/manual/model-switch compaction integration and
cross-platform visual verification remain separate work.

The isolated application checkpoint passed 536 test executions, all-target
Clippy with warnings denied, formatting and the Windows GNU all-target check.
Its fresh GUI capture passed all nine assertions, pinned to binary SHA-256
`7f44823ea465ff8c758c8fa71c3c6b21545fcfc9fac7bfc33b5550e880c3fe2a`.
The report and three unaltered frames are retained under
`rust/visual/native/rules-live-checkpoint-smoke`. Full-mode forcing is checked
through physical controls; mode changes while a card is pending are covered by
the approval unit test because the pending card replaces the composer controls.
