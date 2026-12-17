# Shared native MCP manager

The original `desktop/mcp.js` owns one manager and one runtime per configured
server. Its `init`, `update`, `connect`, `disconnect`, `snapshot` and list-change
handlers define this unit. Authentication remains explicitly configured request
headers; the original does not supply an SDK auth provider or OAuth workflow.

`mcp::manager::Manager` is a weakly registered, profile-owned service shared by
main, split, Quick and routine peers. Its worker persists configuration and owns
one serialized connection actor per server. UI rendering reads cached snapshots
with `try_lock`; it performs no protocol request, persistence or teardown.
Snapshots retain saved server order and Source tool collision/disabled rules.
Notification counters survive stderr floods. Stderr is consumed in bounded
4096-byte chunks rather than accumulating an unlimited unterminated line.

Existing trusted, enabled native configurations connect at startup. Imported
configurations remain untrusted and inert until deliberate approval. This native
trust boundary is retained; Source automatic external configuration discovery is
not introduced by this lifecycle unit. Disconnect is runtime-only and preserves
the saved enabled flag. Metadata edits update admission without reconnecting;
transport edits cancel and reap the previous generation before replacement.
Stale client references reject work immediately when disconnect/edit/remove
revokes admission. Explicit application shutdown joins owned service/connection
workers off the UI thread, including delayed initialization. A profile reopened
while its previous owner retires waits for that retirement before starting.

The stdio environment follows the original installed SDK's platform-specific
default environment plus explicit server overrides, including filtering shell
function values. It does not forward arbitrary parent credentials/environment.
The owned fixture records only its explicitly supplied private paths and PIDs.

Validation: ten manager tests include fourteen actual unchanged-Source/SDK
comparisons, shared startup, inert imports, replacement ordering, revoked stale
references, no-newline stderr overflow, notification retention, profile reopen,
worker unwind and subprocess shutdown. Six existing MCP transport tests remain
the regression baseline. `smoke-native-mcp-manager.py` exercises private-profile
startup, shared windows, disconnect/reconnect, restart and quit during delayed
initialization; `smoke-native-mcp-settings.py` retains all existing form checks.
Both accept an explicitly pinned binary for independent reproduction.

This is a bounded lifecycle checkpoint. The current native MCP form/card layout,
Source external-discovery UX, live in-turn catalogue replacement and full visual
card comparison remain separate work. Existing render captures demonstrate the
actual native state, without claiming complete settings appearance parity.

Independent review checkpoint: the frozen lifecycle implementation was applied
over `528f79c`, excluding concurrent header, server and typography changes.
The full Rust all-target suite, formatting, Clippy with warnings denied and
Windows GNU all-target cross-check passed. The independently built binary
`aaf9008330c8d8a0f12dc237c4de59c567e4622919289e4bdc7152986bdbf9ae`
passed all 12 lifecycle and 15 existing settings-form checks. Curated screenshots
and reports in `visual/native/mcp-manager-smoke` and `mcp-manager-forms` were
refreshed from that exact executable. These exercise actual owned child processes
and visible Quick/Split windows; the private display and profile were removed
after each run. The screenshots retain the existing card appearance differences.
