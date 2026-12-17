# Antigravity account card

The owning original is `src/settings/settings.js`: `antigravityRows`,
`syncAntigravity`, `setAntigravity`, `connectAntigravity`,
`loginAntigravityWithKey`, `disconnectAntigravity`, `paint`, and the 400ms
Antigravity address-input branch. `desktop/antigravity.js` owns status/login,
catalogue discovery, the retained ACP harness and its own tools/permissions.

The original card offers **Connect**, **Disconnect**, a masked **Gemini API key**
field with **Sign in with key**, and **agy path (optional)**. Connect probes the
CLI's existing sign-in; it does not start OAuth or open a browser. The key is
trimmed, handed to `authenticate` once, and cleared when that request finishes,
before a subsequent catalogue refresh. No key is saved by Scoria. The additional
personal/business/Agent Platform buttons in the earlier native panel were not
part of the original card and are no longer presented.

The native transient key uses its own masked input entity and a global
persistence intercept, matching the original's dedicated DOM field. A delayed
login reply clears only that entity in its current generation; navigating to
another provider and editing its key cannot have that other key erased by the
Antigravity reply. A private loopback provider exercises this race physically.

The app opt-in flag is stored separately as `native-antigravity.enabled`, with
legacy `antigravity.enabled` preference compatibility. Disabled accounts do not
probe at startup or when their settings page opens. Successful Connect/key
authentication enables the provider and refreshes its models; catalogue failure
does not undo a successful sign-in. Disconnect clears the app flag and live
availability, cancels stale account results, and uses the existing asynchronous
owned-process shutdown. It preserves the CLI's own authentication, executable
address, cached catalogue, global preferred model and per-chat choices.

Address edits preserve opaque provider JSON, autosave the address without a
generic model/key save, and debounce enabled-account rechecks by 400ms. Epochs
prevent obsolete checks/model lists from winning after edits or Disconnect.
Main/split/Quick account views share the same state; each window owns its probe
cancellation token. No CLI credential files are inspected by the account card.

The backend login now delegates to status after authenticate, matching the
original. This fixes a concrete difference: the earlier native login returned
the raw tier object while the original returns bounded/coerced name/id fields,
a string-only upgrade URI, and the same missing/not-signed-in status shape.

Validation:

- 127 cases execute the actual original card markup, problem/apply and paint
  methods in an inert VM; the native policy matches account transitions,
  translated problems, waiting/connected/tier presentation, exact download link,
  button actions and masked input.
- Storage checks retain unknown settings and reject malformed records without
  overwriting them. Five tier shapes exercise the actual exported original
  status/login against an in-memory runtime, compared with an owned ACP process.
- The ten ACP backend tests and fail-closed CLI-admission test remain intact.
- The account-card physical test covers disabled no-probe, refused sign-in,
  failed/successful transient key handoff and clearing, tier/catalogue, app flag,
  disconnect/reconnect, retained preferences/opaque metadata, address debounce,
  stale stalled-probe cancellation/reap, restart, malformed enabled profile and
  physical quit. The existing fourteen harness GUI assertions are preserved.

Original screenshots are in `visual/antigravity-card-original`; transport
callbacks are inert and only the original markup/state/paint is rendered.
Native screenshots and exact binary hashes are in
`visual/native/antigravity-card-smoke/report.json` and the refreshed
`visual/native/antigravity-smoke/report.json`. Original/native idle, connected,
waiting and refusal screens were compared at 1280×840. The native card uses the
same 408px account-control/260px address widths, original hero mark, translated
labels/hints, 18px hint lines, account-state controls and masked key row. Native
font shaping/rasterization differs, and there are concrete spacing differences
as well. On the reviewed 1280×840 idle frames, approximate Source/native y
coordinates are All services 229/220, hero 267/259, Connect 348/353, key 392/396,
and address 654/666. Source provider rows use 14px vertical padding; this native
checkpoint uses 18px. Source labels use 15px/22.5px; native uses 14px/20px. Source
title/subtitle have explicit 31.05px/18px leading; native inherits their leading.
Source back control has 4px vertical padding; native currently lacks it. Hint
wrapping differs. The shared outer rim, close glyph and scrollbars also differ
and are owned by the separate shared-settings chrome work. These are functional
comparisons with documented visual work remaining, not pixel-identical screens.

Run `python3 rust/scripts/compare-antigravity-card.py` to regenerate the portable
`visual/native/antigravity-card-smoke/index.html` and `comparison.json`. They pair
five matching states, including a typed masked key before submit (not a cleared
rejection field), preserve the raw frames, and record dimensions, full-frame
SHA-256 values, owning-source hashes, report hashes and native binary identity.

The shared account-waiting animation is still outstanding: original
`src/styles/media-settings.css:2485–2497` applies the 1.9-second `compact-wave`
gradient through the waiting text. This card, like the existing native Copilot
card, currently renders the waiting words statically. The still captures do not
prove that animation and this checkpoint does not claim it is implemented.

Independent review of all five pairs also found the connected model-count color,
the waiting row's retained height, and refusal text color/alignment/width still
differ. Those presentation corrections are follow-up work; the functional
checkpoint does not attest complete visual parity. The isolated checkpoint
passed the full Rust test suite, separately from the captured UI/protocol runs.

All CLI runs use executable copies under `SCORIA_OWNED_CLI_ROOT` and private
profiles. The new harness asserts every required provider field and executable
ownership before launch. Malformed configurations exercise the existing early
finder/shared-spawn guard, which rejects default discovery and outside/symlink
paths before a process can start. No installed CLI, real account sign-in,
credential directory, external provider or paid inference is used in this unit.
The earlier Copilot fixture incident remains documented separately in
`copilot-auth-native.md`; this report does not revise its unknown-read boundary.
