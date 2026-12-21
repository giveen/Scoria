# Basalt settings and owned engine lifecycle

Owners: `src/settings/settings.js` (`basaltRows`, `initBasalt`) and
`desktop/basalt.js` (`BasaltManager`, Prometheus parsing and management API).
The card has no separate vendor account login. It manages an optional locally
launched engine and a server address that may also refer to a separately managed
service. Stop and quit only reap children this app actually launched.

The native card uses original branding, translations and fields, native path
dialogs, a scanned configuration selector, Launch/Stop with state and expandable
logs, address/manual model/context autosave, six telemetry groups, per-model
load/unload, loading-state disablement and VRAM reserve. Config context fills
missing model context while explicit handwritten limits retain the common model
rules. Generic provider controls and raw JSON panels are replaced by the actual
card. Preference/key metadata preservation reuses the ordinary-card revision and
catalogue generation guards; engine controls never replace active chat choices.

Telemetry/status run concurrently off the UI thread, at the original two-second
visible-card cadence. Address identity guards discard results for an old server.
Closing settings stops polling. Each model/reserve/engine operation has its own
pending state; a slow model request does not block stopping the owned engine.
Requests retain existing bounded timeouts/body limits and disable automatic
environment proxies and redirects, matching direct original Node requests.

Physical quit testing found that relying on entity Drop could leave an engine
child alive. The new weak state registry stops admission synchronously at quit
and serializes spawn/registration with background shutdown. Children are drained,
signalled, escalated after three seconds when necessary, and reaped. The registry
does not contain arbitrary external PIDs. A dedicated subprocess test keeps
manager owners alive during shutdown, verifies reaping, and rejects late launches.

`tests/basalt_card.rs` compares 55 cases against the original UI closures and
original manager VRAM callback, including exact binary-fraction `toFixed` rounding,
telemetry fallback, memory/percentage formatting, loading controls and JS numeric
input coercion. `tests/basalt.rs` retains discovery, literal HTTP route/payload and
owned process tests, plus the held-owner shutdown regression.

`scripts/smoke-native-basalt-card.py` drives real GPUI on private Xvfb against an
owned Prometheus/management peer. Its executable is a sleeping Python mock in a
temporary engine directory. Checks cover telemetry, named load/unload, valid and
invalid VRAM requests, selected configuration/context updates, hidden-card polling,
mock launch/readiness/logs/Stop and application-quit cleanup. No host Basalt
service, model engine, GPU or real account is contacted. Its report pins the binary.

Final physical proof records 19 passed checks and no error on binary
`ba839d47e25cdb3a911444bcbcfa37c78cfe4ab092aadc0d6efcb35fdc93e9ee`.
The fixture also holds a model POST while selecting a configuration, launching,
stopping, and quitting: unrelated pending model owners cannot disable engine
cleanup. Disabled controls retain their focus handle while leaving tab order, so
Escape still closes settings and stops polling during the held request. The report
SHA-256 is `ff72a6cf65667b5b9e14290cd11b39792ab1e4f096940f2b9545bcfb44c69625`.

`capture-electron.cjs --basalt-card-screens` renders the actual original card with
original closure bodies and matching isolated state. The fixture exposes closures
without modifying production source or enabling unsafe eval. Run
`scripts/compare-basalt-card.py` for three frame pairs under
`visual/basalt-card-comparison`. Native typography, scroll positions, focus,
selector presentation and animation differ. These screenshots do not prove
cross-platform dialog interaction or real hardware/service behavior. App-size
scaling of the two shared card modules is coordinated with the separate Size unit.

Review follow-up: the selected native configuration caption currently shows
`Alpha.json`; the original select shows `Alpha.json (33037)` with its actual port.
The native expanded option list includes the port. Restoring it on the selected
caption remains required; the Size worker currently owns the shared panel.
