# Workspace kind, navigation and composer drafts

The original `Chat.isPlainChat` (`src/chat/chat.js:102`) classifies an existing conversation by its saved `record.kind === 'chat'`; only a new conversation uses the selected workspace. `Chat.agent` returns false for that classification before offering Scoria's local agent loop. Native navigation now follows that saved kind, filters each workspace's list/search, remembers its last record, and persists the selected mode separately from calendar/settings navigation. Quick always begins in Scoria mode without changing the main workspace preference.

The original `Library.create/createTemporary` uses the private home for Chat and temporary records, ignoring a selected project. The actual sidebar caller (`script.js:289–295`) calls `Chat.newTemporary` (`chat.js:417–430`), which preserves the selected workspace kind: Scoria temporary retains the local agent loop, while Chat temporary remains plain. Native new records preserve that kind; temporary records remain absent from the index and carry `memoryOff`. The memory guard follows JavaScript truthiness for `memoryOff`, including malformed-but-truthy imported values. Project `AGENTS.md` remains gated by the explicit project record scope. Native Copilot receives only supplied tools and denies unlisted permissions. Antigravity deliberately retains its source-owned harness tools/permissions (`desktop/antigravity.js:8–10`); plain kind does not disable that original harness.

Original `src/ui/script.js:453–481` explicitly keeps unsent files in memory and persists text only. Native caches those files per draft slot, flushes text at the source 300ms debounce and at navigation/send/lock/exit, and restores the main draft on startup. Protected text uses the original interoperable sealed envelope. Existing opaque body fields, including a pending native fork snapshot, survive text updates. Older native attachment snapshots can still be loaded and are cleared only after a successful submitted-history save. Malformed drafts refuse destructive overwrite. Temporary prompts are never written as drafts.

The original Quick composer is a separate `QuickChat` Chat/input (`quick-chat.js:249`) without the main `keepUnsent` persistence hook; its unsent input stays in memory across hide/reopen. The split pane saves only an existing record's `id` (`split-view.js:147–149`, `Conversation.id` at `chat-helpers.js:963–965`), so a blank split never owns the main `new`/`new-chat` slots. Native automatic draft callbacks, first-send cleanup and quit flush respect those ownership rules. The focused `smoke-native-workspace-quick.py` report passes 8 physical checks on pinned SHA-256 `0c75d94bcb829ad54fe298b383a4078205cd8b7ba7ac7e3556ecaeb10dfd8887`, including main text plus blank split typing, Quick typing/send/hide/reopen, quit and main restart.

`record-workspace-mode.cjs` evaluates the actual original classification, workspace transition, new-record placement and memory guard expressions. Rust tests compare those results and check protected draft/opaque-field preservation. `smoke-native-workspaces.py` uses an owned loopback provider, original WebCrypto fixture, private GTK file picker and isolated software-rendered desktop. It checks tool/project/memory boundaries, kind persistence, text/files navigation and protected drafts without accessing user accounts. `visual/workspace-comparison/index.html` compares three actual source/native screens using the same transcript/image/text bodies; pixel differences are reported and visible styling differences remain.

Initial validation: 6 Rust tests compared 10 original classification cases, 6 navigation transitions, 4 creation cases and 32 memory cases, plus native persistence/security checks. The physical workspace report passed 29 checks on pinned SHA-256 `3c2c36cc12699d5948a3e0d6376b01466a3b22940c674d9b2fb697756bb33aaf`, including actual GTK-selected memory-only files, 300ms text autosave, restart restoration, and original WebCrypto-sealed drafts. The independent edit/regenerate regression passed 40 checks on pinned SHA-256 `8ea0c664a19b8a41d79995a8056224b29f59e32b323a54a7042088dc0b58d155`, captured independently while concurrent shared changes were in progress. The earlier background-switch, unsaved-edit and plain-tool gaps listed here are superseded by the updates below. Source private-home subfolder names and native private-space identifiers still differ.

## Update 2026-12-19: parked turns and split memory

Native turns now park safely across workspace and chat switches instead of blocking
navigation: stream events, checkpoints and final replies continue to save to the
owning chat; returning restores the conversation and a finished reply, and selecting
a chat with a parked turn promotes it back. Pending approvals travel with the parked
turn. Password changes and Delete All are blocked while a turn is parked, and parked
turns are cancelled on quit/drop. Per-workspace split memory stores an existing
secondary chat id, open state and divider ratio, and restores it when returning if
that chat still exists and differs from the primary chat; switching keeps open
per-chat message editors and does not allow switching while `ask_user` is open.

Evidence on the combined tree: `workspace_mode` Rust tests 7/7 passed;
`smoke-native-workspaces.py` 32/32 physical checks, `smoke-native-workspace-quick.py`
passed and `smoke-native-split.py` 4/4 physical checks passed, all on the rebuilt debug
binary.

## Update 2026-12-19: parked-turn lifecycle

Parked turns now follow Source's background lifecycle more closely:

- A question card that is open can move with a parked turn, and a question that
  arrives while a turn is parked is kept waiting instead of being interrupted. The
  question mark and answers are restored when that chat opens; its waiting worker
  receives the same reply. A parked question marks the chat record unread, sends the
  Source `notify.asks` notification and opens on notification click. Parked approval
  requests likewise send the Source `notify.approve` notification.
- A finished parked turn saves the Source-compatible top-level `unread: true` on its
  chat record before saving the conversation, sends a completion notification only
  for a nonempty successful reply without a rule-stop marker, and clears the unread
  mark when the chat is opened. Background routine/helper worker completions also
  persist the unread mark. Notification display failures are kept as a background
  status and do not replace a saved reply.
- Background helper wake skips chats with a parked turn so two turns cannot write the
  same chat. When the parked turn ends, the shared helper runtime closes that turn,
  refreshes snapshots and starts the normal helper wake for the finished reports.
- Switching chats or workspaces while a message edit is open keeps that edit with
  its owning chat instead of cancelling or refusing the switch. Message editors are
  keyed by `(chat id, message index)` with a unique input key per editor, so edits in
  several chats can stay open at once; Save/Cancel target one message, and only
  active-chat edits block Relock, Close/clear-locked, fork and new-chat guards.
  Returning to a chat focuses its existing editor, and cancelling one editor leaves
  the others open.
- The active workspace tab shows Source's calm green activity dot while another
  workspace has a running parked/active/split turn, routine or working helper.

`Scoria::sidebar_chat_busy` and `Scoria::sidebar_chat_unread` expose the parked-turn
busy state and saved unread flag, and `ui/chat_list.rs` now renders those row marks
and colours. Plain Chat now runs the Source limited tool loop with its system
prompt, dynamic notes, memory/protected/chat-key handling and temporary-chat
exclusions; `ui.rs` skips legacy memory/Rules injection for plain chats, drains
plain note/memory events into Source-style `noted`/`reminder`/`memory` transcript
entries and refreshes Notes data/count. Settings → Memory now reads and writes the
shared Source `store/memory`, with one-time migration of legacy preference records;
the full agent prompt reads the same store. The combined workspace run passed 34/34
physical checks on the rebuilt binary, including exact six-tool plain filtering,
Source `store/memory` notes, temporary exclusions and background-turn persistence.
Remaining gaps in this slice are closed: routine/calendar pills render and open
their editors, split pairs persist and group in the sidebar, fork rows match Source
padding/active glyph presentation, and message editors coexist per chat. Full split
scroll parity, complete sidebar visual parity (protected-title blur, all row icons/
actions, unread presentation, anchored routine editor) and pill enter animations
remain open.

## Update 2026-12-19: pills, pairs and parallel editors

- Plain Chat routine/calendar pills use Source shapes and localized time words;
  manual and scheduled routine entries render, and pills open the matching routine
  or calendar editor. Details and evidence are in
  [plain-chat-tools.md](plain-chat-tools.md).
- Saved split pairs live in `prefs.extra["nativeSplitPairs"]` using Source
  `SplitPairs` semantics (`clean_pairs`, `set_pair`, `remove_pair_for`, `prune_pairs`,
  left/right/ratio). Opening a split remembers the active pair and divider ratio;
  selecting a paired chat restores the two panes when the display has room; closing
  a split forgets the active pair; unpair closes an open pair or forgets a hidden one.
  The sidebar renders a `.chat-pair`-style `Split View` group with the close control,
  active inset border, paired chat branches (other pair roots never nest) and the
  Source 10/26/42 fork indentation and active fork color.
- Message editors are stored in a `BTreeMap<(chat, at), Editing>` with unique input
  keys. The cross-chat edit refusal is removed; only active-chat edits block fork,
  relock and clear-locked cleanup, and focus returns to the chat's existing editor.

Unpaired selection while a split is open closes the split with `forget:false`
(keeping the saved pair), then opens the selected chat single; missing-chat pairs
are pruned on sidebar render and persisted. Validation on debug binary SHA-256
`7b9703daa11150d6d6d7075e22af96cfc7d4786963d282e195578e31aab8073a`:
`workspace_mode` 8/8 (new split-pair semantics), `routine_words` 2/2,
`plain_tools` 12/12, `message_edit` 7/7, `scoria` bin 56/56, all-target Clippy
`-D warnings` clean; `smoke-native-plain-pills.py` 15/15,
`smoke-native-split-pairs.py` 15/15 (grouped pair with fork branch, missing-pair
prune, restore with saved ratio, branch selection closing the split while keeping
the pair, re-restore, unpair closing the second pane),
`smoke-native-multi-chat-edit.py` 12/12 (simultaneous editors across chats and
per-chat cancel), `smoke-native-message-edit.py` 43/43,
`smoke-native-split.py` 4/4, `smoke-native-routines.py` 14/14, workspace 34/34,
reminder 12/12 and memory-settings 17/17.

## Update 2026-12-19: sidebar visuals, anchored routines, split scroll and pill motion

- The sidebar now renders Source-style locked veiled titles, mark precedence/icons, unread dot/glow, hover split/pin/more actions, and the top-right header routine pill; the routine list/editor is an anchored overlay with outside-click and Escape dismissal. See [sidebar.md](sidebar.md).
- `thread_scroll` ports Source `onScroll`/`syncBottom` rules (48 px follow distance, 120 px bottom-button threshold, 64-entry LRU memory). Each pane owns a `ScrollHandle` and state; panes share an `Arc<Mutex<ScrollMemoryStore>>`. Opening/promoting/workspace switching (including switching to a locked chat) saves and restores scroll; following calls `scroll_to_bottom`; far-from-bottom panes show the 44x30 glass bottom button that jumps to bottom immediately (not the Source eased jump).
- `pill_motion` follows the Note (1012 ms), Memory (820 ms) and Routine/Calendar (1080 ms) enter timelines (room, settle, label, chip, text, go) with Source easing parameters. Only newly appended unseen `(index, PillKind)` entries animate after chat load/new/promote resets; wrappers use stable IDs and `with_animation` respects reduce-motion. Note, memory, routine and calendar transcript pills use the shared timeline. The native approximation changes pill height for scale, shifts label/text horizontally instead of Source's clip-path reveal, and omits Source's note/routine/memory sign stroke and pen, routine rim and clock-hand keyframes; final static frames match prior rendering.
- Focused checks on debug binary SHA-256 `6817bc5ca33a444af7abab657e51318e760f5acaef730d8bfb33bad003a1e168`: `sidebar_visual` 4/4, `pill_motion` 4/4, `thread_scroll` 4/4, `sidebar_and_scroll_assets_have_visible_ink` 1/1, all-target Clippy `-D warnings` clean, build clean. Physical smokes: routines 14/14, plain-pills 15/15, sidebar-sections 21/21, split-pairs 15/15, workspaces 34/34, forks 40/40, state protected 14/14.

Remaining gaps: the scroll jump is immediate rather than Source's eased jump and follow uses `scroll_to_bottom` rather than the spring loop; SVG veiled-title blur is an approximation; hover-only row actions omit `:focus-within`; pin-limit refusal has no shake/relabel timer; the routine pill omits the `is-away` scale/easing transition; pill enter motion uses height-based scale, horizontal label/text shift instead of clip-path reveal, and omits sign/pen/rim/clock-hand keyframes; the routine editor keeps simplified fields/buttons; fresh source/native visual pairs, real backdrop glass and Windows/macOS runtime remain open.
