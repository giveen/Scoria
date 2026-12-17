# Rules files and native handlers

This unit ports `desktop/rules.js` storage and the command/HTTP handler backend. It does not claim that Rules settings, event matching or agent integration are complete. Those layers must supply the execution policy and retain/await asynchronous work.

## Ownership and integration

`RulesStore::new(user_home, private_root)` and `Handlers::new(user_home, private_root)` require explicit absolute paths. A profile/capture must pass its owned fixture home; these APIs never discover or read the real home themselves. `Handlers::with_environment` additionally accepts a complete environment snapshot and an existing `Commands` owner for tests. The production constructor snapshots the ambient environment and uses the shared `Commands` registry.

The Rules directory is `<user_home>/Scoria`, project rules are `<project>/.openghost/rules.json`. User reads/writes preserve hooks and unknown JSON fields. Claude `.claude/settings.json` and `.claude/settings.local.json` discovery is read-only. Imports are data, never commands to execute automatically.

Project snapshots expose a SHA-256 digest of the exact file bytes, including a BOM. `trust_project(folder, expected_digest)` requires the digest the user reviewed; changed bytes cannot inherit that approval. Editing an untrusted existing file does not trust it. A new or previously trusted file retains trust only for the bytes the native writer actually wrote. A deterministic post-write replacement test verifies that an external replacement is not accidentally trusted. The trust key follows the source's lowercased resolved lexical project path on every platform.

`Options.approved` defaults to false. Only trusted native policy may set it; neither `handler` nor imported `scope/from` JSON can approve execution. Caller policy must reject protected/read-only/ineligible workspaces and bind project execution to the reviewed current digest. The handler backend additionally rejects private application folders before command or HTTP effects. Trust does not make a command an OS sandbox.

`Handlers::run(id, handler, input, options, cancel)` is asynchronous and returns `Result<Value>`. Approval/private-folder/stopping/duplicate-owner errors are `Err`; completed transport outcomes are source-shaped JSON. `cancel(id)` signals the owner, `shutdown().await` cancels and waits for that manager's work. Callers must retain and await async handlers and invoke shutdown at app exit. The shared command registry provides app-wide child shutdown; it does not replace the manager's HTTP shutdown. A duplicate live ID is rejected instead of overwriting another owner's cancellation slot.

## Source behavior retained

- Direct argv execution, Bash/sh/Git Bash/PowerShell selection, PowerShell exit-code forwarding, JSON stdin without a newline, project cwd fallback, and `${NAME}` interpolation of commands/argv. Ambient `ELECTRON_`/`npm_` variables are removed; explicit command extras follow the source's override order.
- Timeouts use JavaScript number coercion with the source's 600s fallback and 1–3600s clamp. stdin and HTTP bodies use the shared JavaScript JSON-stringification helper, including float and integer-property ordering.
- stdout and stderr are separate, preserve ANSI/control text and keep the first 65,536 UTF-16 units. Streaming UTF-8 decoding spans reads. HTTP strips its UTF-8 BOM; command output retains it.
- HTTP posts JSON, merges case variants of header names in source order, expands only allowlisted ambient/project variables, and ignores command-only extra environment values. Non-2xx responses retain their text and return code1. URLs containing credentials are rejected before any request, as in Fetch.
- HTTP transparently decodes gzip, deflate and Brotli. The cap applies to decoded text, not compressed wire bytes. The response is drained with bounded chunks after the retained prefix fills; success requires complete EOF. Later network errors, cancellation or timeout discard that prefix and cannot produce a successful allow result. A fixture sends a valid allow-shaped JSON prefix, advertises a huge remaining body and stalls; native returns timeout with empty stdout.
- The journal rotates before append only when the current file exceeds 2MiB, preserves caller-supplied `at`, reads rotated then current records, ignores malformed lines and returns the last 2000 matching records.

## Deliberate containment differences and limits

Original `runCommand` waits for the child `close` event, including inherited stdout/stderr. Its `kill` helper refuses when the leader's `exitCode` is already set. An actual-source fixture exits the leader, leaves an inherited-pipe child alive for 2s and sets a 1s timeout: Source marks timedOut but cannot close the descendant pipes until their natural 2s completion. The native raw-handler path keeps the unreaped leader PID reserved, kills the owned process group at the deadline/cancel and then reaps. A handler that exits with a no-stdio background child also has that group cleaned up. This is an intentional cleanup strengthening for app-owned handlers; it is not an assertion that Source kills these children. A process deliberately creating a new session can escape a Unix process group; this API is not process isolation.

Normal shell/Git tools retain their existing background-server survival and exit-grace behavior. The contained mode is selected only by the raw handler API. Both use the same existing process registry and lease lifecycle. Unix uses wait-without-reaping before final cleanup; macOS calls its POSIX waitid because nix does not expose its wrapper there. Windows raw children start suspended, are assigned to a private Job Object and are resumed after assignment. Windows and macOS runtime behavior still require native-platform CI/manual verification; Linux tests are not evidence of execution on those platforms.

The existing native private-reader limit (20MiB) also bounds rules/import files and journal entry sizes; symlinks/nonregular files and private project scopes are rejected. Atomic writes reuse `Store` temporary-file/sync/rename logic. Rust strings cannot represent a lone UTF-16 surrogate produced by Source's exact `.slice` at an astral-character boundary; native retains the valid prefix. That representational difference remains explicit rather than being labeled byte-identical.

## Evidence

`tests/support/rules-backend.cjs` loads the actual unmodified Electron backend in a VM with an owned temporary home and stubbed Electron IPC. It tests 13 JSON roots, new/external/edited/trusted/changed project files, journal coercion, four Linux/Windows filesystem availability profiles with nine launcher/timeout cases and five command interpolation cases, owned HTTP requests, three compressed response formats and the inherited-pipe lifetime case. It executes only disposable fixture programs and loopback peers.

`tests/rules_store.rs`, `tests/rules_handlers.rs` and the private trust-race unit test add review-digest binding, unknown-field preservation, read-only import discovery, strict rotation/last 2000, private/symlink/nonregular rejection, raw stdin/environment/cwd/argv, independent stream caps, timeout/cancel/duplicate-ID/shutdown/drop cleanup, HTTP header and response/error behavior, compressed-body bounds and incomplete-body refusal. Existing `tests/commands.rs` regressions cover the normal command lifecycle, including completed background servers surviving app shutdown.

This backend unit has no new screen. Rules GUI screenshots and agent-event integration evidence belong to their later UI/runtime integration units.
