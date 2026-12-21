# Helper agents foundation

Reference: `src/core/helpers.js`, `src/chat/chat-helpers.js` (`Desk`, `Conversation` helper
state) and `src/agent/agent-tool-schemas.js` (`spawn_agent`, `wait_agent`, `send_message`,
`interrupt_agent`, `list_agents`). Recorded source words/limits/notes/schemas are in
`rust/assets/helpers.json`.

## Implemented so far

- `scoria::helpers::state`: pure conversation-local helper state — words/short text, wait
  limits, report/transcript formatting, restore/store, spawn/message/interrupt/list/stop/
  wake guards and action ordering matching Source.
- `scoria::helpers::runtime`: retained helper jobs with an opaque conversation `Handle`,
  per-run cancellation independent of the parent turn, runner-provided futures, wait
  wake-ups and report-once delivery, revoke/release and owned shutdown/reaping.
- `scoria::desk`: app-owned peer file claims and shared-work leases. Resolved claim paths
  come only through workspace admission; Build/Git jobs are serialized across overlapping
  folders; revoked or closed seats cannot claim or lease; recent finished peers are bounded
  and expire after 30 minutes.
- Agent-loop binding: `AgentContext.helpers: Option<runtime::Tools>` enables the five
  recorded helper schemas (`spawn_agent`, `wait_agent`, `send_message`, `interrupt_agent`,
  `list_agents`) and the original `# Helpers` prompt section. Calls run through
  `Runtime::execute_blocking` with the parent turn's cancellation for waits only. Each
  helper job has its own cancel token, and finished jobs are joined on the next helper call
  or shutdown. Without `helpers`, the tools are not advertised and model calls return
  `Error: helpers are not available here.` Helper calls do not require user approval or
  fire tool Rules hooks, matching the other app-owned tools.

- `scoria::helpers::runner`: real provider-agent helper runner bound per chat at send
  time. Helper turns reuse the chat's provider, completion options, workspace, permission
  grants, MCP clients and skills, get their own session id, checkpoints and cancellation,
  and run with `helpers: None`, no questions/plans/routines. Helper approval requests are
  declined (helpers cannot own the main window's permission prompt) and Antigravity is
  rejected with a clear error.
- `scoria::helpers::store`: load/save/remove stored helper arrays at
  `store/helpers/<chat id>.json`, matching Source's per-chat key and native delete list.
- App wiring (`ui/helper_panel.rs`): the running app keeps one helper runtime with lazily
  restored per-chat conversations, binds the runner and `AgentContext.helpers` on each
  main chat send, calls `new_user` for new user turns, polls runtime snapshots every
  250 ms, and persists changed helper lists for plain non-temporary chats. Opening a chat
  restores its saved helpers; app quit closes the runtime.
- Helper island UI: a top-center capsule shows working/done/stopped state, opens a panel
  listing helper title, elapsed seconds, activity/done/stopped/failed state and the first
  report line; rows select a target, working rows and the header offer Stop / Stop all,
  and single-line tell input sends to a working helper. `helpers.*` strings come from the
  existing dictionaries.
- Automatic reports and wake: the agent loop takes unread helper reports at every model
  step and before ending a turn, adds them as a native note, and marks them reported.
  When a main turn ends, stopped reported helpers become spent; when helpers finish while
  the main turn is idle and the active chat is saved, unlocked, non-plain and
  model-ready, the app starts an internal continuation turn without a visible user
  bubble. Locking a chat, deleting all chats or deleting a Quick chat revokes the helper
  conversation, cancels and reaps jobs, and clears `store/helpers/<chat id>.json`.

## Evidence

- `cargo test --test helpers_state`: 5 source-differential suites executing the original JS
  state helpers for words/short/limits, transcripts/notes, actions/inbox/reports, restore
  and wake guards.
- `cargo test --test helpers_runtime`: 7 owned async cases for concurrent helpers, parent
  end/wait cancellation, report-once, shutdown/cancel/reap, factory/conversation isolation
  and panic reporting.
- `cargo test --test helpers_desk`: 8 focused cases for overlapping peers, finished notes,
  atomic holder/claim, named-file detection, lease serialization, cancellation/deadline/
  revocation and close behavior.
- `cargo test --test helpers_agent`: 5 loopback-provider cases: schema registration and
  prompt gating, spawn/list/wait/send/wait execution and plain-text tool results, parent
  cancellation ending `wait_agent` without cancelling or dropping the helper job
  (followed by shutdown reaping), `interrupt_agent` stopping the owned job and the next
  helper call reaping it, disabled-helper behavior, and unread helper reports injected as
  a native note, marked read, clearing wake readiness and revoking a stopped conversation.
- `cargo test --test helpers_runner`: 2 cases: real provider-agent runner completes a
  helper turn without helper tools or the `# Helpers` prompt, and helper store round-trips
  two helpers, restores them into a runtime conversation and removes the key when empty.
- `python3 rust/scripts/smoke-native-helpers.py`: 12 physical loopback checks: spawn via
  main agent starts a real helper turn, working state persists, capsule/panel shows title
  and close control, Stop persists a stopped helper with its messages, a second spawn
  completes with its report, both helpers stay under `helpers/<chat>.json`, capsule/panel
  show the finished report, the main agent wakes automatically with the report note and
  marks it reported, and helper turns receive no helper tools or prompt.

## Remaining gaps (required for full parity)

- Runner details: helper approval prompts are always declined instead of bridged, helper
  rules hooks and compaction notes are not wired, Antigravity helpers are unavailable,
  and split-pane/quick chats have no helper surface. Internal wake turns reuse the last
  send's provider/options binding; they do not re-resolve credentials or changed model
  settings on their own.
- Persistence/eviction limits: protected chats do not seal helper records yet (lock
  clears them instead of keeping sealed records), trashing a chat keeps its helper file
  until permanent deletion, and routine chat deletion and split-pane lock/delete edges
  still need review.
- Wake scope: automatic wake starts only for the active chat; a saved background chat
  waits until the user opens it. The wake turn reuses the active chat's current model
  guard and does not run a separate per-chat coordinator yet.
- Desk integration: register peers at turn start, route file claims/leases in file and
  command tools, revoke on lock/delete/eviction and surface peer notes.
- UI parity: no stacked tone ghosts/ring, per-step expansion, queue/watch controls, asking
  state, motion, toast/deed wording checks across all seven languages, split-view
  ownership or source/native visual comparison gallery yet.

## Update 2026-12-19: sealed persistence and background wake

Helper records now use a Source-compatible `{version: 1, items}` store shape and are
written in a sealed envelope when the chat has a protection key; legacy plain records
still load, lock/relock keeps the sealed record, and delete revokes and removes it.
Inactive chats wake through a hidden background worker when helpers finish, while the
app blocks opening a chat during a background wake. Evidence: `helpers_runner` 3/3,
`helpers_state` 5/5, `helpers_runtime` 7/7, `helpers_desk` 8/8, `helpers_agent` 5/5,
and `smoke-native-helpers.py` 18/18 physical checks with no error. Helper approval
prompts, helper Rules hooks, split/Quick helper surfaces and full visual parity remain
open.
