# Copilot authentication fingerprint lifecycle

Original `desktop/copilot.js` acquire (315–330) reuses its SDK only when the
resolved CLI path and token SHA-256 prefix match. Its tokenDigest retains the
first 16 hexadecimal characters; changing either component stops the old SDK
before creating a replacement. The unchanged Source acquire/status/stop runs in
`tests/support/copilot_auth.cjs` over the original test suite's in-memory protocol
child. 35 path/key/reuse/stop cases, including empty, whitespace and Unicode keys,
match the native opaque signature helper.

Native admission serializes signature comparison, old-generation cancellation,
owned child reaping and new spawn. A fresh reply can adopt a transition it
initiated before the card's 400 ms model probe. An already-bound reply retains its
signature after process drop and must start a fresh turn after credentials
change; its history/effects are never replayed automatically. Same-fingerprint
status/model checks preserve pending replies. A queued older Disconnect cleanup
cannot reap a newly adopted generation. No-tools compaction remains disposable
and retains the parent reply's matching credential scope.

Protocol fixtures run in separate subprocesses because each test's independent
CLI path would otherwise correctly invalidate another test's global Source
authentication scope. The existing same-config concurrent-turn assertions remain
concurrent inside their isolated process.

## Fixture admission incident and correction

On 17 December 2026, two failed new auth-GUI startup attempts used a malformed native
provider JSON fixture that omitted required `ProviderConfig.name`. The owned
fixture produced no protocol records; the app's fallback discovery selected
`/usr/bin/copilot`. Known invocation: `/usr/bin/copilot --headless
--no-auto-update --stdio`, with no pasted fixture token. The UI returned
`CLI disconnected: End of stream`; no successful account/model result or tool
effect was observed. Transport status attempts `connect`, can fall back to
`ping` only on a method-not-found response, then attempts `auth.getStatus` if
handshake succeeds. Diagnostics were drained, so the exact successful RPC
boundary and whether the installed executable read local account state cannot be
reconstructed. These failed runs do not establish no-account-access. The agent
did not edit CLI/account directories; the executable's local reads/writes cannot
be attested. A subsequent process inventory found no
remaining process matching the attempted headless invocation or owned capture
CLI paths; no unrelated process was killed.

The corrected fixture supplies every required config field and asserts that the
configured executable is its owned file before launching. Additionally all
`NativeCapture` app environments explicitly set `SCORIA_OWNED_CLI_ROOT` to their
private temporary root. When this fixture-only environment variable is set,
Copilot and Antigravity refuse missing, relative or outside configured paths
before default PATH/home/absolute-location discovery. Shared `Connection::spawn`
also requires a canonical regular executable inside that root and rejects
symlink escape and parent traversal. The ordinary environment, account paths
and production discovery behavior are unchanged when this variable is absent.
The capture helper keeps its normal PATH and tools.

`tests/cli_fixture_guard.rs` runs in its own private environment and checks empty,
relative, installed-path, outside-owned, symlink-escape, non-executable, directory
and parent-traversal cases through both provider finders and generic spawning.
Malformed config fallback returns CLI-missing without executing an outside
marker fixture. A valid explicit owned CLI still performs the actual protocol
status request. No real provider executable is launched by this guard test.

## Verification

The scoped protocol suite now has 18 passing tests. New cases cover matching
metadata refresh, changed token/path revocation, a fresh first send before the
debounce, bound-owner replay refusal, delayed old Disconnect cleanup, attempted
Allow after token change, and an already-completed effect's retained tool ledger
without a second prompt. Existing concurrent replies, cancellation, no-tools
summaries and in-loop compaction assertions remain intact. Copilot 7, card 3,
Antigravity 9, fingerprint 1 (35 Source transitions) and fixture-guard 1 tests
also pass.

The guarded physical auth fixture passes 13 checks: malformed settings cannot
discover an installed CLI; the opted-in owned account loads a real catalogue;
a debounced PAT change reaps the old approval's process while Settings remains
open; its file is never written; a fresh token reply creates only the explicitly
approved new file, with one prompt per reply and unchanged global preference.
Final report/pin are in `visual/native/copilot-auth-smoke/report.json`.
The ordinary Copilot card (31), protocol approve/deny/Stop/quit (16), and
Antigravity (14) physical regressions also pass with strict fixture admission.

The older Antigravity GUI fixture advertised 12,345 tokens, which the original
Settings.collect minimum-window rule correctly excludes. Its protocol fixture
now supports an optional context override, keeping the default 12,345 and all
backend mapping assertions. The GUI explicitly advertises/checks 128,000, which
the original chooser accepts; product filtering is unchanged. Live mode later
changes preserve this test context. The startup Copilot card also distinguishes
native legacy manual rows from a real cached catalogue and waits for background
credential readiness before the initial CLI sync, matching Source's refresh of
an empty catalogue without replacing saved model choices.

The isolated root-owned checkpoint then passed all 505 test executions,
all-target Clippy, formatting and Windows GNU all-target checking. Its independently
built executable `3c1372f233c1c637900cf4be494d78455d61e799fb20e814cc6c4d91ea112365`
passed the 13 guarded authentication GUI checks again. The checkpoint report and
negative-case/revocation/completion frames are retained in
`visual/native/copilot-auth-checkpoint-smoke`.
