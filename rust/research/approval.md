# Native purpose cards and ASK exceptions

Approval now takes the composer's place, using the original purpose headline,
app-derived effect, up to three place chips, expandable command or file diff,
Deny/Always allow/Allow actions and the exact scope hint. The details preference
persists across cards and restarts. A misleading description does not change the
effect: `rm owned.txt` with purpose “Inspect one owned fixture” still says
“Deletes files”. The original terminal/file/folder/globe SVGs are compiled assets.

`permissions/approval.rs` ports `AgentTools.approvalRule` and the implemented tool
branches of `describe`; `command_description.rs` ports the POSIX and PowerShell
parsers for effect/place labels. Regexes and command tables are recorded directly
from the original by `scripts/record-approval-data.cjs`. The unchanged entire
`agent-tools.js` is the oracle: **1,179 rule-key cases** and **498 description cases**
across Linux/macOS/Windows cover quotes, substitutions, heredocs and comments,
wrappers, redirections, Git flags, Windows statements, path chips and MCP metadata.
None of those oracle commands executes.

Always Allow keeps Ask selected. Shell/Git exceptions match the exact request and
working folder; file changes match the project or exact outside file; MCP grants
match that tool in that conversation. They are consulted only in Ask, after the
classifier asks. Auto still asks for a risky request even if Ask saved an exception.
Execution's independent workspace/private-store guards remain enforced.

`permissions/store.rs` preserves the original `permissions/<id>` format, 128-rule
limit, UTF-16 key-length bound, deduplication and protected `{version:1,sealed:…}`
envelope. It rereads on every tool, so another owner resetting the file applies at
once. Writes merge under the existing shared Store transaction. Missing, locked,
revoked, unreadable or malformed state never grants access. The app owns a revocable
handle whose key is dropped for all clones on lock, owner replacement or drop.
Fork's existing whitelist excludes these grants.

The real card saves before sending Allow. While saving its controls are disabled;
failure leaves the original request pending with the source retry message. The
completion checks the request UUID before touching the card, and cancellation is
checked immediately before writing. The unlocked Scoria Ask chat menu exposes the
original Reset ASK permissions action when rules exist. No model argument supplies
an exception, mode, storage handle or protected key.

Six storage tests include 36 calls to the unchanged original `Library` permission
methods on inert adapters and bidirectional original WebCrypto/native AES envelopes.
They also cover concurrent merges, reset across owners, malformed storage, final
commit failure, cancellation, deleted chats, key revocation and limits. Nine real
loopback agent tests cover save-before-effect, exact repeat versus changed request,
reset on the next tool, saved grants ignored in Auto and independent private guards.
The existing three UI state tests retain stale-card and worker-owner protection.

`scripts/capture-electron.cjs --approval-screens` captures four actual original
ApprovalCard/Deck states in the original composer: command, expanded command,
expanded edit and save failure. Its tool bridge executes no commands; the failure
uses an explicitly rejecting fixture callback. `scripts/smoke-native-approval.py`
captures the matching native states through real provider/agent approval events and
tests durable repeat, changed request, menu reset, failed-save retry, the actual
password dialog, process restart, protected grant reuse and protected reset. All
effects use owned temporary files and loopback peers on private Xvfb/lavapipe.

The final extended report passes **40/40 physical checks** against pinned binary
SHA-256 `0f9134c8f5324701cd4f567bd515c84aa487855457bf15e97495249aa2c80e98`;
its report SHA-256 is
`f27ed43e2d5d0bc818bb43a54b65eb1327e980e72aa1dfc4d4e9893cd8e1ad48`.
The command and mode regressions pass **14/14** and **28/28** against the preceding
functional binary `7d5dbc1a2772bd6c49d6b12545de48974bdab523e9352108d6fb4266c4b7b9e6`.
The final renderer-only refinement restores source diff padding, 12.5px/19px
monospace text, sign column, colors and row backgrounds; its extended suite includes
the expanded-details states and repeats all grant/lock/restart interactions.
`scripts/compare-approval.py` pairs all four untouched screenshots in
`visual/approval-comparison/index.html`. Different background histories and message
toolbars are visible and make whole-screen differences unsuitable as a parity score.
Focused Clippy, UI tests and Windows GNU all-target compilation pass. This does not
establish native Windows/macOS interaction behavior.

The original word/reveal/deck animations and multiple queued-card stack are still
required presentation work. Place hover tooltips and selectable command/diff text
also need their source interaction treatment. This unit covers implemented file,
shell, Git and MCP tools; wider external-file scope, project rules and the broader
agent/browser/media harness remain required. The captures do not claim full-app or
cross-platform runtime parity.
