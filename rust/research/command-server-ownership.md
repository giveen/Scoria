# Conversation-owned server observations

This unit connects the existing live plan proof flow to actual listeners started
by that conversation's native commands. It does not give a proof callback any
permission to start commands, and it does not discover host services.

## Original behavior

`src/chat/chat-helpers.js` supplies the fixed `SHARED.server` classifier and
`DESK.settle` (2500ms). `rust/scripts/record-command-servers.cjs` records those
values from the actual module; 827 actual-module cases exercise coercion,
multiline matching, word boundaries, case, non-ASCII whitespace and negatives.

`Chat.runShared` saves global listening ports before a server-like shell command.
`Chat.afterCommand` polls every 500ms for new ports, associates them with the
conversation, records `{kind:'server',port}` in its open plan journal, and appends
the app note to the command reply. `Chat.proofIO().servers` returns live entries
owned by that conversation. `tests/support/command-after.cjs` executes that actual
method with inert owned observations; the native agent's app note is compared
byte for byte with it, together with the actual persisted tool response and
journal event.

## Native ownership and lifecycle

An opaque Rust `commands::servers::Owner` is bound to an app-selected chat and one
Commands registry. It is neither deserializable nor sourced from tool metadata.
`PlanContext` shares its owner across turns. Only actual admitted process records
pin the journal. The owner is stored outside the journal, preventing a strong
reference cycle. Locking, deleting or evicting the conversation revokes its
observations and releases those pins. Revocation rejects stale owner clones and
serializes with observed command spawn/adoption; it sends no signals to completed
background services.

Process validation and pruning perform no reads under the principal admission
lock. Only the final in-memory insertion holds it and rechecks owner,
cancellation and deadline; journal pins are acquired at that commit. A concurrent
test suspends validated owned-process work, completes revocation before allowing
it to proceed, then proves the stale insertion cannot restore observations or
retain a journal. Revocation does not wait for that read/validation stage.

For a Linux server-like command, an inherited private Unix socket carries only
the shell's background PID hints and a final frame. It never parses stdout for
ownership or ports. The shell postlude preserves the original exit status and
stdout/stderr; missing/malformed frames produce an observation error alongside
the original command result. Unowned ordinary commands retain their old path.

The leader remains waitable through listener adoption. Its anchored PID, session,
process group, UID and start time must match; candidate children must share that
anchor. Descendant traversal starts only from already-verified owned processes.
Pinned `/proc/<pid>` directory descriptors prevent later reads from following a
reused PID: [the Linux proc documentation](https://www.kernel.org/doc/html/next/filesystems/proc.html)
specifies this behavior even though the descriptor does not reserve the PID.
After normal leader exit, command-group kill authority is immediately revoked.
The retained server registry has no kill operation. Existing command cancellation,
drop, timeout and shutdown ownership tests remain unchanged and pass.

Listener lookup reads socket inode links only from verified owned processes, then
stream-filters the process network namespace's `tcp`/`tcp6` tables against that
inode set. Unrelated rows are discarded without retention or exposure. There is
no host PID enumeration, TCP connection/probe, service scan or guessed port. Reads,
rows, descriptors, descendants and retained records have explicit budgets and
cooperative cancellation/deadlines. Before/after observation prevents an old
conversation listener being attributed to a later command. The proof callback
refreshes current process/socket metadata before returning ports.

## Explicit differences and remaining work

Original global port differences can attribute an unrelated process to a command.
The native implementation requires proven ownership, so it deliberately excludes
that case. Daemons that detach into a new session or lose all verifiable ancestry
before adoption are not claimed. Listeners are sampled metadata, never authority
to access a service; no network probe establishes readiness. No observations are
restored from persisted/model-supplied metadata on restart.

Linux is implemented and tested. Windows/macOS observation returns an explicit
unavailable error; ordinary commands still run, and no empty-success backend is
substituted. Platform-native identity/socket observation remains required.

The current upstream ECMAScript engine over-folds U+017F under legacy `/i` for
this pattern. This fixed ASCII-literal classifier alone uses ASCII folding and
case-sensitive matching while retaining ECMAScript whitespace/multiline behavior.
The actual Source differential suite verifies that transformation. Generic Rules
regex compatibility is a separate owning unit; this is not a general workaround.

## Verification

`command_servers` covers actual owned loopback background listeners, another
conversation, an unrelated live fixture listener, exact output/status, repeated
observation, approval/foreign/stale principals, normal-exit cancellation races,
journal pin release and actual agent/server journal integration. Five Linux units
cover forged unrelated PIDs, dead/reused identity rejection, arbitrary comm bytes,
owned-inode filtering and concurrent revocation. Existing Commands and live Plan
suites remain intact.

The existing 20-check physical Plan smoke passes using a pinned native binary
and private Xvfb/software rendering. A separate seven-check actual GUI flow starts
an owned fixture web server through `run_bash`, observes its real port, calls the
real preview renderer, returns all four phone/desktop light/dark images, preserves
the Source first-refusal/second-completion proof handshake, persists the site's
`shots:true` evidence and reaps the fixture. The screenshots show the actual
completed conversation and checked plan panel. Existing Source PlanIsland paired
frames remain in `rust/visual/plan-comparison`; this unit adds no new widget.

Final physical pin: `dcdc583880ac9af1f132e49a04efe205bf9892e9431c4d7427f1480e634a9a14`.
It was built from dirty original worktree HEAD `36251d4`, including concurrent
MCP/header/typography work, after the separate regex compatibility checkpoint. The selective
manifest records only this unit's production/evidence paths. The final existing
Plan smoke clicks the unique `you` word after its unchanged full waiting-label
assertion: OCR read the equally visible `Waiting` as `Witting` on the new header.
No production workaround or assertion removal was used.

Eight new integration tests, five Linux ownership units, 11 existing Commands
tests and nine live Plan tests pass. All-target Clippy and Windows GNU all-target
checks pass. These results do not establish macOS/Windows server observation
parity or complete Scoria feature parity.

## Independent review checkpoint

The v2 bundle, including the concurrent revocation fix, was applied over
`f15ce9b` without concurrent header, helper or MCP-card changes. The complete Rust
all-target suite, formatting, Clippy with warnings denied and Windows GNU
all-target cross-check passed. Independent executable
`5dc2d5070eda05bb8cd6a96d3939bd68539475374359a1bceff1dc7b0980652d`
passed seven actual owned-server checks and all 20 existing Plan GUI checks.
Reports and curated screenshots were refreshed from that executable. The server
report verifies that its recorded fixture child was reaped.

The first independent GUI run reached its persisted final answer, but sparse OCR
dropped underscores in the synthetic completion marker. The fixture now replies
with the exact human-readable `Owned server plan completed.` string; both stored
completion and visible-text assertions remain. Fixture shutdown/reaping also
runs on an assertion failure, before the temporary workspace is removed. No
production behavior changed to accommodate OCR. The failed report is retained
outside the repository at `/tmp/scoria-command-server-root-ocr-failure.json`.
