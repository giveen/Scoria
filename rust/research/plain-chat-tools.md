# Plain Chat limited tool set (native backend)

Source plain Chat is not a tool-less chat. `Chat.chatToolsFor` in
`src/chat/chat.js` allows exactly these tools when the selected model supports
tools:

1. `web_search`
2. `fetch_url`
3. `memory` (only when global `Memory.on` is true)
4. `notepad` (when the chat has a notepad)
5. `routine` (when `Routines` is available)
6. `calendar` (when `CalendarAgent` is available)

The order matches `AgentTools.schemas` filtered by `chatToolsFor`. Plain Chat
never receives local file, shell, git, browser, skills, plan, ask_user or
helper schemas. Source `useTool` has a separate plain branch: `notepad`,
`routine`, `memory`, `web_search` and `fetch_url` never ask for approval, and
`calendar` forces `mode: 'ask'` even when the chat is in Auto or Full so editing
a user-owned calendar entry still shows the approval card. Unknown tool calls
return `Error: that tool is not available in Chat mode.` Source `Chat.rules`
returns `null` for plain chats, so no Rules hooks or Hook prompt fire.

## Native implementation

New module: `rust/app/src/agent/plain_tools.rs` (re-exported from
`rust/app/src/agent.rs`). `AgentContext` is unchanged so existing callers and
tests keep compiling. The plain loop is a separate public entry point that
reuses the existing provider retry/resume, checkpoint, compaction and streaming
machinery without the Rules hooks:

```rust
pub fn run_plain(
    config: &ProviderConfig,
    initial: &[Value],
    system: &str,
    scope: &AgentContext,
    plain: &PlainContext,
    event: impl FnMut(AgentEvent),
    cancel: &AtomicBool,
) -> Result<Value>;

pub fn run_plain_with_options(
    config: &ProviderConfig,
    initial: &[Value],
    system: &str,
    scope: &AgentContext,
    plain: &PlainContext,
    completion: &CompletionOptions,
    event: impl FnMut(AgentEvent),
    cancel: &AtomicBool,
) -> Result<Value>;

pub fn run_plain_with_options_and_waits(/* same, plus retry_waits_ms */) -> Result<Value>;
```

`plain_tools::schemas(scope, plain)` returns the six Source schemas in Source
order with their exact descriptions and parameters (calendar uses the existing
`calendar_tools::schema`). `plain_tools::context_notes` builds Source's plain
Chat dynamic notes (state, notepad, routines, calendar, memory) as user notes
only when changed. `plain_tools::execute` owns the six tool handlers and
returns plain text tool results, matching Source rather than JSON-quoting them.

### UI wiring

`ui.rs` now runs the plain loop for saved Chat records and temporary Chat
records. It builds `PlainContext::new(chat_id)` with `tools` from the resolved
catalogue entry (`tools != false`), `notepad` for a saved non-temporary chat,
`calendar` while the app is not read-only, global/per-chat/temporary memory
flags, protected/guarded flags, the unlocked chat key, and the note-event sink.
The existing `AgentContext` keeps `routines` only for a saved unlocked chat;
plans, questions, helpers and Rules stay unset in plain mode. The worker calls
`agent::run_plain_with_options`, maps `Delta`, `Checkpoint` and `Approval` to
the existing stream events, and keeps append-steps checkpoints. The system
prompt is `plain_tools::system_prompt(...)`, including the full Source
`FORMAT_GUIDE` from `src/chat/chat-helpers.js` in `agent/plain_format_guide.txt`;
legacy global memory/Rules prompt injection and `skills.prepare_turn` (skill
catalog and `/skill` instructions) are skipped for plain chats. User context
still precedes the system prompt as in other chats. On completion the event
queue is drained (including parked turns) and persisted as Source transcript
entries: `noted` (with `edited`), `reminder`, and one merged `memory` entry per
reply. Note pills render with the Source sign, label, truncated text and Open
button, open the Notes panel at that note, and show Done when the note is
ticked. Memory pills render as `Memory updated` + View and open Settings →
Memory. The Notes panel data/count reloads and the badge refreshes.

### Tool behavior

- **Web search / fetch_url**: blocking HTTP(S) with Source limits (5 MiB,
  30 s), redirect following (5 hops), cloud metadata host refusal, content-type
  text detection, HTML readable extraction, one-space JSON pretty printing,
  40,000-character pagination and Source error strings. Search uses DuckDuckGo
  HTML with Bing fallback and unwraps `uddg`/Bing `u` links. Endpoints are
  configurable for owned loopback tests; defaults are the public Source sites.
- **Notepad**: reads/writes Source's `notes/<chat>` `{version, items, next}`
  format. Agent adds/edits use a native equivalent of Source `NoteFormat`
  (`fromText`/`toText` via `note_document`), preserve done/edit/reminded
  fields, emit `PlainNoteEvent::{Added, Edited, Ticked, Reminded}`, and return
  Source `PAD` messages. Protected chats keep notes sealed with the chat key;
  missing keys return an explicit error and leave the sealed record untouched.
- **Routines**: uses the shared `RoutineService` with `own: false`,
  `by: "agent"`, chat id and effort; checks protected/availability; formats
  Source English rule phrases and Source success/error messages. It does not
  ask for approval; approval happens when a due routine executes.
- **Calendar**: reuses `calendar_tools::execute`; forces `Mode::Ask` for
  `needs_approval` user-entry edits/moves/removes and returns Source's
  `The user declined this change...` text on denial. Agent-added entries get
  the chat id attached after execution.
- **Memory**: reads/writes Source's `store/memory` `{version:1,on,next,items}`
  with 400-character records and 60-record limit, Source `MEMORY` messages and
  all off/chat-off/locked/full branches.
- **Errors**: malformed JSON arguments return Source's `the arguments are not
  valid JSON...` tool text; other unsupported tool names return `Error: that
  tool is not available in Chat mode.`

## Evidence

- `rust/app/tests/plain_tools.rs`: 10 loopback tests. They compare all six
  native schemas with the actual unchanged Source `agent-tool-schemas.js`
  executed in Node, check schema filtering/order, exercise web search and fetch
  against a loopback HTTP fixture (DDG result/unwrapping, Bing fallback, HTML
  readable, JSON, binary, 404, long-page pagination, redirect, metadata
  refusal, malformed JSON, unsupported tool), notepad CRUD/sealed-store/events,
  `pill_text` stripping, routine add/edit/pause/resume/remove, calendar
  forced-Ask approval and chat attribution, memory persist/update/forget with
  emitted memory events, and Source error branches. No external network,
  account or inference is used.
- `rust/app/src/memory.rs`: 3 unit tests for Source store schema/round-trip,
  add/update/remove/clear/next-id/mutate behavior, UTF-16 400-unit cleaning and
  truthy id parsing, and one-time legacy migration.
- `rust/app/src/ui.rs`: `plain_events_append_source_note_and_memory_pills`
  verifies turn events become note/edited/reminder transcript entries and one
  merged memory pill without reloading notes for memory-only turns.
- `rust/app/src/preferences.rs`: `legacy_memory_cleanup_only_writes_stale_fields`
  verifies stale legacy fields are cleared, defaults stay untouched, and a
  clean preferences file is not rewritten.
- `rust/app/src/agent/plain_tools.rs` unit tests: 2 cases for NoteFormat
  round-trip and first-line/list parsing.
- Existing regressions after the shared-loop refactor: `agent` 8/8 and
  `retry_resume` 7/7 pass.
- Command checks: `bash rust/scripts/native.sh test --test plain_tools`
  (8 passed), `--lib agent::plain_tools::tests` (2 passed), `--test agent`
  (8 passed), `--test retry_resume` (7 passed).

## Update 2026-12-19: routine and calendar pills

Plain Chat now renders Source-shaped routine and calendar pills in the
transcript:

- Routine `add`, `edit`, `pause`, `resume` and `remove` tool calls emit
  `PlainNoteEvent::Routine` entries with Source kinds `set`, `changed`, `paused`,
  `resumed` and `removed`; manual routine Save/Remove append the same entries to
  the owning chat. Scheduled and manual workers attach `routine:{id,at}` and the
  message `at` to the user entry, so the transcript renders `kind:"ran"` with the
  localized run time instead of plain message text. Clicking a routine pill opens
  that task in the Routines editor (`Command::OpenRoutineFromPill`).
- Calendar `add`, `edit`, `move`, `done`/`undone` and `remove` emit
  `PlainNoteEvent::Calendar` entries with Source kind names, title, occurrence
  key, reminder flag and a `when` formatted through the localized
  `cal.today`/`cal.tomorrow`/`cal.yesterday` and `sidebar_model` date words.
  Plain `add` also assigns the chat id. Clicking a calendar pill opens the saved
  entry on its occurrence day in the calendar editor
  (`Command::OpenCalendarFromPill`).
- Routine `say` uses `routine_words::pill_say` (first letter capitalized like
  `Routines.say`); `RoutineRule.when` is implemented in `routine_words::when`
  with the same locale and today/tomorrow/yesterday rules as Source. Both
  routine and calendar cards share `notes_panel::action_pill` for the Source
  sign/label/chip/text geometry, tooltip, aria text, dimmed paused/removed
  states and Open control.

The Source glyphs `routine.svg`, `calendar.svg` and `split.svg` are registered
in the native asset list. Focused tests cover the new event shapes and rendered
entry JSON and all calendar action branches, including clearing a moved
occurrence's time without falling back to its old time (`plain_tools` 12/12,
`routine_words` 2/2, `scoria` bin tests 56/56).
Physical checks: `smoke-native-plain-pills.py` 15/15 renders changed, ran and
calendar pills from a saved plain chat and opens the matching routine (changed
and ran) and calendar editors; `smoke-native-routines.py` 14/14 proves the real
manual set/remove pills, pill-to-editor opening and a scheduled worker's ran pill
and preserved unsent draft; `smoke-native-reminder-overlay.py` 12/12 still passes
with the note/reminder/memory pills and tooltip.

## Remaining gaps

- Skill cards/pills in the plain Chat transcript are still not rendered; note,
  edited-note, reminder, memory, routine and calendar pills are rendered.
  Note/reminder cards beyond the reminder overlay remain part of that follow-up.
- The plain memory note and tool require the shared `Memory.on` flag in the
  Source `store/memory` file; temporary and per-chat-off chats suppress both.
  Settings → Memory now reads, adds, edits in place by record id, removes, clears
  and switches that same store, and the full agent prompt also reads it; older
  profiles with only `native-preferences.json` records are migrated once when no
  store file exists, and the stale legacy preference copy is then cleared.
  Source memory tidy and fact-keeper integration remain open.
- Plain web cancellation is checked before/after requests and redirects, not
  during a stalled socket read; blocking reqwest cannot abort mid-read.
  Non-UTF-8 charset fallback is limited to UTF-8 lossy decoding.
- Full calendar tool still does not attach the chat id on add; the plain path
  sets it after execution without changing `calendar_tools.rs`.
- MCP tool schemas are not advertised in plain mode. Source `chatToolsFor`
  adds dynamic MCP names in some builds but its plain `useTool` branch rejects
  any name outside the six, so native keeps the explicit Chat-mode error.
- Note, memory, routine and calendar transcript pills now share `pill_motion`
  enter timelines; helper/split/Quick-specific surfaces outside the shared
  transcript path and fresh reduced-motion/visual captures remain open.

## Combined-tree validation (2026-12-19)

`plain_tools` 12/12, `workspace_mode` 8/8, `routine_words` 2/2, `message_edit`
7/7, `agent` 8/8, memory unit tests 3/3, preferences tests 2/2 and the `scoria`
bin tests 56/56 passed; all-target Clippy with `-D warnings` and the debug build
passed. `smoke-native-workspaces.py` passed 34/34 checks, including exact
plain-tool filtering, memory-store notes and temporary-chat exclusions.
`smoke-native-reminder-overlay.py` passed 12/12 physical checks covering Source
note/reminder/memory pills, the memory pill tooltip on hover, the reminder card
over an open plain chat, the persisted sent occurrence, and Show opening the
calendar entry; `smoke-native-memory-settings.py` passed 17/17 checks proving
Settings → Memory lists store records, ignores and clears legacy preference
copies, migrates legacy records when the store is missing, switches the store
`on` flag, edits records inline by id, removes an emptied edited record on
commit, and adds, removes and clears records. `smoke-native-plain-pills.py`
passed 15/15 checks and `smoke-native-routines.py` passed 14/14 checks.

## Final combined-tree validation (2026-12-19)

On debug binary SHA-256 `7b9703daa11150d6d6d7075e22af96cfc7d4786963d282e195578e31aab8073a`:
`plain_tools` 12/12, `workspace_mode` 8/8, `routine_words` 2/2, `message_edit`
7/7, `scoria` bin 56/56, all-target Clippy `-D warnings` clean, and physical
smokes all passed on the same binary: `plain-pills` 15/15, `split-pairs` 15/15,
`multi-chat-edit` 12/12, `reminder` 12/12, `message-edit` 43/43, `split` 4/4,
`routines` 14/14, `workspaces` 34/34 and `memory-settings` 17/17.

## Update 2026-12-19: pill enter motion

Transcript note, memory, routine and calendar pills now run the Source enter
sequences through the shared pure `pill_motion::PillTimeline` and per-chat
unseen-entry tracking (reset on chat load/new/promote). Focused tests cover all
four total durations, start/end frames and delay order; `pill_motion` 4/4 passed
and the debug build smoke reruns passed `plain-pills` 15/15 and `routines` 14/14.
The native approximation scales pills by height, shifts label/text horizontally
instead of Source's clip-path reveal, and omits Source's sign stroke and pen,
routine rim and clock-hand keyframes.
