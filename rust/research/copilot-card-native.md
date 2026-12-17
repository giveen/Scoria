# Native Copilot account card

Owning Source: `src/settings/settings.js` copilotRows (282–312), syncCopilot
(755), copilotProblem/setCopilot/connectCopilot/disconnectCopilot (854–908),
connected/working and paint; `src/settings/providers.js` explain;
`desktop/llm.js` Copilot IPC; `desktop/copilot.js` status/models/stop/acquire.

The Source Connect action checks the official CLI's existing authentication.
It does not launch device authentication, login, or a browser. The native card
now has that account row, translated installation/login explanation and links,
optional masked PAT field, keyboard-operable reveal button, account waiting and
error states, automatic catalogue validation, and model count. Invented generic
CLI-path/model/save/refresh/cancel controls are absent from this card. Existing
saved explicit executable configuration remains supported by the backend.

Source Disconnect clears the app's CLI opt-in and account display, and stops the
owned Copilot SDK; it preserves official CLI sign-in, pasted token, accepted-token
state and catalogue. Consequently an accepted PAT remains available after
Disconnect. The native nonsecret `native-copilot` flag merges opaque fields;
credentials stay in the platform credential store, with an unsaved hint when the
keychain refuses the write. Editing preserves provider metadata and global
preferred model. Debounced checks reject stale credential/catalogue generations.
Main and Quick peers share account state; closing one peer does not discard a
completed credential-writer result observed by another peer.

Native Disconnect is reconnectable and separate from permanent application quit.
`prepare_disconnect` advances a Copilot generation and cancels registered user
turn owners on the UI thread; `finish` kills/reaps only previously registered
Copilot children on a worker. Spawn admission is serialized with registry
mutation; a stale turn cannot start a new runtime or replay an old approval after
reconnect. New-generation runtimes and unrelated ACP/CLI processes survive an
older disconnect's cleanup. Global quit remains the existing shared CLI shutdown.

## Evidence

`tests/copilot_card.rs` runs 217 cases against actual unchanged original methods:
167 markup/account/paint state cases and 50 model-error wording cases, plus
owned storage corruption/opaque-field checks. No source behavior is reimplemented
as the reference oracle. Core backend regression: Copilot 7, scoped streaming 13,
Antigravity 9, and card 3 tests pass. The new disconnect test blocks at a real
native write approval, disconnects, attempts Allow, checks no file was written,
rejects stale-turn replay, reconnects a new turn, and keeps another owned generic
CLI alive.

`smoke-native-copilot-card.py` uses a private profile, owned protocol executable,
private missing D-Bus endpoint and software renderer. Its 31 physical checks
cover CLI refusal/connect/disconnect, optional PAT acceptance/rejection/clearing,
reveal/conceal by mouse/keyboard, stale metadata cancellation and process reap,
metadata/preference preservation, and pending tool cancellation. The pending
child is checked dead while Settings remains open, before closing that overlay
could independently deny an approval. Fixture tokens are never persisted in
profile JSON; no real vendor/account/credential directory is accessed.

`smoke-native-copilot.py` retains the owned tool approval/denial, one-prompt
session continuity, Stop and physical Ctrl+Q regressions using the actual Source
card actions and current purpose-card labels. Exact pins and check results are
in the corresponding `visual/native/*/report.json` files.

`capture-electron.cjs --copilot-card-screens` captures five actual original card
states using inert transport callbacks and fixture account/catalogue values.
`compare-copilot-card.py` builds the five-pair gallery and SHA-256 manifest in
`visual/copilot-card-comparison`. Screenshots preserve both engines' actual
rendering; they are not image-edited to conceal layout differences.

The root-owned isolated Copilot checkpoint passed all-target Clippy, formatting,
the 32 focused card/Copilot/stream/Antigravity tests and Windows GNU all-target
checking. A separately built checkpoint executable
`71f200811d843a2f99241f24b7eb545344a65da6efef5a5a2365462ec10d6eb0`
passed all 31 card GUI checks again. Its report and three control/approval states
are retained in `visual/native/copilot-checkpoint-smoke`.

## Remaining measured differences

The native waiting account label is static; original CSS animates a text shimmer.
The paired screenshots show native font metrics, wrapping, small row-spacing and
link/back/close-icon differences. These are visual follow-ups, not a pixel-parity
claim. The CLI protocol adapter still uses reply-owned processes rather than the
original singleton SDK client: exact cache/billing/performance equivalence has
not been established with real accounts. Additionally Source acquire changes
its authentication fingerprint after a debounced token change and stops its old
SDK; native token edits currently cancel metadata probes, while a live reply
authenticated with a prior token is only revoked by explicit Disconnect or Stop.
That key-change lifecycle requires a subsequent source-backed unit.
