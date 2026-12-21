# Source permission classifier

The implemented native file, shell, Git and MCP tools now use the original
Ask/Auto/Full decisions. `permissions.rs` is pure: it receives app-owned mode/cwd
and discovery annotations, performs no I/O and never reads permission from tool
arguments. The differential fixture evaluates the entire unchanged
`src/agent/agent-tools.js` with inert adapters and calls its public `needsApproval`,
`inside` and `place` APIs. The current matrix matches 1,818 cases across Linux,
macOS and Windows, including path collapse, ASCII word boundaries, Unicode
whitespace/casing, shell risks, Git flags and strict annotation types. Recorded
regex data comes from the original expressions and is reproducible with
`scripts/record-permission-patterns.cjs`.

Mode is a live application-owned handle, not a snapshot Full boolean. Each tool
checks the current mode. Changing Auto to Ask while a model request is in flight
therefore makes the next tool ask. Different conversation owners receive separate
handles. The existing UI mode setter also rechecks a pending request: if the new
mode permits it, the card and its reply channel are cleared together. Requests keep
their original cwd, discovery annotations, mode owner and cancellation owner;
forwarding a routine's card to the main window does not grant that routine the main
chat's mode. Card actions carry UUIDs, so a stale Allow/Decline action cannot settle
a newer request. Stream events from a replaced turn, another chat or a read-only
owner cannot mutate the current conversation or clear its card.

Source decisions preserved include:

- Ask permits in-project reads and source read-only Git queries without a card.
  Shell calls still ask. Native skill readers map to the read-only source `skill`
  operation; routine mutations retain their approval requirement.
- Auto permits safe in-project file changes and shell commands that pass the
  source's risk/outside-path heuristics. Risky requests still ask.
- MCP helpers are quiet in Auto. Other MCP tools are quiet only when discovery
  says `readOnlyHint === true` **and** `destructiveHint === false`. Missing,
  contradictory or model-supplied hints cannot substitute for that metadata.
- Full bypasses the classifier's approval cards, while execution validation remains
  in force. Model arguments such as `mode`, `approved` and `readOnly` do not change
  the app's selected mode.

The classifier is a heuristic, not an OS sandbox. Source Git has non-obvious cases:
`git version` is read-only, while `git --version` is not recognized as a read-only
subcommand; `git diff --output=...` loses read-only status but is not classified as
risky, so Auto permits it. Those results match the oracle. Separately, native Git
execution now refuses arguments containing or canonically resolving to the native
profile, including symlink aliases and new children. This extra guard preserves the
port's private-store boundary and does not claim to sandbox arbitrary approved code.

Native filesystem execution remains stricter than the original outside the project:
the classifier can permit an external read in Auto, or request approval in Ask,
but the current native filesystem backend still rejects paths outside its workspace.
Wider external-file scope and attachment-specific exceptions remain required work;
this unit does not silently widen those execution boundaries. Browser/media tool
classification and the full source purpose/Always Allow card UI remain separate
work as those tools and presentations are ported. The subsequent
[purpose-card and durable ASK exception unit](approval.md) implements the scoped
Always Allow storage, reset and composer card for the currently implemented tools.

Validation includes the unchanged-source matrix, real loopback agent turns for
Ask/Auto/Full, risky Auto denial, live downgrade, MCP helpers/hints and independent
private-profile rejection. Three UI-state tests cover atomic card settlement, stale
UUIDs and forwarded worker ownership. `scripts/smoke-native-permissions.py` exercises
the actual mode control, safe Auto, risky denial, a live downgrade between tools,
Full, source read-only Git in Ask, and granting a now-safe pending request by
changing mode. All effects use owned temporary files and loopback peers on private
Xvfb/lavapipe. `smoke-native-commands.py` now follows source read-only Git behavior
while retaining shell Allow/Decline/Stop/Quit coverage; its earlier e9a5236 evidence
is historical, not a claim about the revised classifier.

The classifier checkpoint's historical physical suites passed **27/27 permission checks** and **14/14 command
checks** against the same pinned executable, SHA-256
`557a4cfacf85e3d11dfdddb8bc6e813c26d4aa1365ef4dda8fec8b05f8517ccf`.
The directories below now hold refreshed purpose-card reports, documented in
`approval.md`; the following hashes identify the earlier classifier evidence.
Reports and actual native captures are in `visual/native/permissions-smoke/` and
`visual/native/commands-smoke/`. Their report SHA-256 values are respectively
`7c9bf9a3254f73199c973e9bd6ce1b2608ba5b5873308199860367481f0ea647`
and `76bd507803798ede6cba4044a7b6856f9a9af49d57532465df5652d1bd798451`.
These are interaction checks of live modes and effects, not an original/native
purpose-card appearance comparison. Linux all-target Clippy and Windows GNU
all-target compilation pass; Windows/macOS runtime approval interactions remain
required.

## Update 2026-12-19: external file scope

File tools now expand `~`, resolve physical symlink targets, allow approved/Auto
outside-workspace reads/writes when allowed by the active policy, and deny
private-profile and escaping symlink paths; approval display uses normalized symlink
targets. Evidence: `tests/external_scope.rs` 4/4 plus existing approval/permission
suites. Attachment media exceptions, saved Always Allow grant persistence and
approval-card presentation parity remain open.
