# Native Copilot integration

The native application uses the installed official GitHub Copilot CLI, launched with
`--headless --no-auto-update --stdio`, and its Content-Length JSON-RPC protocol.
The CLI owns its signed-in account. An optional user-supplied GitHub token is passed
through `COPILOT_SDK_AUTH_TOKEN`, with `--auth-token-env` and `--no-auto-login`.
The token does not enter command arguments or provider JSON.

`kind: copilot-token` records the intent to use a saved token. If that credential is
unavailable, the request fails before launching the CLI; it does not silently use a
different account. CLI-owned login does not require an API-key credential store.

The settings panel supports installed/account status, refresh, cancellation and
model discovery. Model groups, context/output limits, vision and reasoning-effort
mapping are checked against the actual original `desktop/copilot.js` exports.

## Reply and tool lifecycle

An opaque `copilot::Turn` owns one user reply. Completion options clone its owner
through the native agent loop. Copilot receives one `session.send`; its v2 RPC tool
handles or v3 pending-tool requests wait while Scoria checks permissions and runs
the scoped tools. The next model step returns the real results to those handles
and continues reading the same session. Unoffered tools/permissions are refused.

An altered model, system prefix, tool schema or incompatible checkpoint starts a
fresh session from the saved history. `session.idle` ends a reply, matching
`desktop/copilot.js:660–674`. A last-owner drop releases a waiting reply even if a
tool approval was cancelled before another provider call. Reaping runs off the
GPUI event thread. A 15-minute waiting-tool lease backs up explicit scope cleanup.
The application quit observer also kills/reaps its registered CLI children, including
an in-flight account probe, and prevents a spawn racing the shutdown snapshot.

Writes and reads use bounded queues and frames. Cancellation also works when a
CLI stops reading a large prompt, rather than blocking on a full stdin pipe.
Cleanup sends pending-call cancellation and session abort/detach/delete, then
closes stdin and reaps only the child this reply owns.

Compaction explicitly marks its request as a side job. Its no-tools request always
uses a separate disposable session, even though completion options carry the
reply owner. Like the source's `sideModel`, it selects a zero-multiplier model
when the CLI catalogue offers one, falling back to the selected model otherwise.
No claims about real billing are established by the fixture tests.

## Evidence

- `tests/copilot.rs`: native process/framing/account/catalogue checks and original
  model-mapping differential tests.
- `tests/copilot_stream.rs`: original prompt-format differential tests, retained
  v2/v3 tools, concurrency, ownership, blocked-stdin cancellation, real scoped
  approval/denial and successful/failed compaction with completed checkpoints.
- `scripts/smoke-native-copilot.py`: physical account/model controls and native
  file-approval, denial and stopped-stream workflows against an owned CLI fixture.

The fixtures never contact GitHub, inspect host CLI account files or run the real
CLI. Each GUI report records the exact binary hash.

## Remaining parity and validation

The source shares one warm CLI process across concurrent replies; native currently
owns one process per concurrent active reply and reaps it on completion. This
preserves the tested pending-tool protocol but changes process count/startup and
still requires performance and real-CLI validation. Neither implementation keeps
the completed reply's session open after `session.idle`.

Real account/model/billing validation, premium-request quota display, complete
disconnect/sign-in help and original account-panel layout remain open. Windows
and macOS process launch/discovery are implemented in part but not validated.
Antigravity's ACP adapter remains separate and unimplemented.
