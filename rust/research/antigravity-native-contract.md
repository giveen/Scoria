# Antigravity ACP port contract

Reference: `desktop/antigravity.js` and its actual protocol fixture in
`tests/antigravity.cjs`. Antigravity uses the official `agy acp` CLI with newline
JSON-RPC, rather than raw Google OAuth tokens or a reverse-engineered HTTP API.

Native transport uses the shared bounded owned-child/framing core in `cli_rpc.rs`.
The retained Copilot wrapper still uses Content-Length framing; Antigravity uses
the same process ownership/quit registry with newline JSON-RPC framing.

## Original lifecycle

- Discover the official executable, respecting the configured path and platform
  install locations. Spawn `agy acp`; initialize ACP v1 with client filesystem
  and terminal capabilities disabled.
- Authentication remains inside the CLI. `authenticate` supports
  `gemini-api-key`, `oauth-personal`, `oauth-business`, and `agent-platform`.
  The first requires a non-empty key and sends `_meta.apiKey`, capped to512 UTF16
  units. Other flows are driven by the official CLI. No token-file inspection.
- Status/model probes create serverless sessions, observe initial commands/context
  size for450ms, then close them. Model discovery can fall back to `agy models`;
  usage comes from the bounded `agy usage` process output.
- Main chat sessions persist across user turns. Preserve `agySessionId`, `agyHash`,
  `agyCount`, and `agySystemHash`. Exact prefix/system compatibility permits a
  tail-only prompt; a persisted compatible fingerprint can use `session/resume`
  after process restart. A pre-prompt incompatible/unsupported resume starts fresh.
  A failed or uncertain `session/prompt` must not cause another paid/effectful turn.
- Apply offered model, effort and session-mode options. The harness owns its tools;
  Scoria's app-tool loop must not execute its internal tool activity as new calls.
  Preserve content/thinking, activity, slash-command and context usage updates.
- Preserve original permission selection: live-session `allow_once` first, then
  legacy allow-ID/name fallback. No live session or no matching option cancels.
  Unoffered filesystem/terminal client RPCs are refused. The source fallback can
  select an `allow-always` ID if no allow_once exists; the differential cases
  characterize actual behavior rather than relying on the comment alone.
- Cancellation sends `session/cancel`; failed/aborted sessions are dropped so a
  later turn cannot continue a partial harness transcript. Application quit must
  reap owned children, including a prompt/approval still in flight.
- Generated images can arrive inline or through cited files. File reads are
  limited to the working folder and this session's official brain/artifact roots,
  known image types and original size/count limits. Outside paths stay references.

## Native caller context

`SessionContext` contains an opaque profile/chat identity, working
directory, mode, temporary/side-job flags, sanitized MCP/extra directories and the
persisted fingerprint. A progress callback can carry reasoning/activity/commands.
Permission selection stays source-compatible inside the ACP adapter.

The result carries fingerprint fields plus actual `contextUsed/contextWindow`.
The UI persists compatible metadata and uses the harness context count. Disposable
summary calls must not enter a retained chat session; prediction/asides stay empty
without launching the CLI, as the source does.

## Pure-helper evidence

`tests/antigravity_helpers.rs` characterizes62 structured result cases against the
actual original models, MCP/dirs/commands/usage, prompts/prefix hashes,
thinking/modes, chunk extraction, CLI model-list parsing, inline image metadata/types
and registered permission callback.

The JS reference loads the source unchanged, appending private test exports only
in memory. Its initialize/permission fixture uses streams/EventEmitter and never
spawns agy, reads account files or contacts a network. This is helper evidence,
not a full parity claim. Date parsing evidence
covers CLI ISO/RFC-style output, not every legacy V8 date form; lone-surrogate
boundaries remain outside the current native-string evidence. No behavior
differences have been waived and no migration obligations have been attested.

## Transport and physical evidence

`antigravity/protocol.rs` multiplexes live chats and probes over one warm official
CLI, matching the source process/session layout. The actor never executes client
filesystem or terminal methods. `session.rs` serializes each chat independently,
preserves successful sessions, and refuses to retry an uncertain prompt.

The native provider settings expose status, model refresh, API-key/OAuth login,
CLI path, account allowance and disconnect. API keys go directly into official
ACP authentication, then leave the input; Scoria does not save Antigravity keys.
Chat completion bypasses Scoria's own tool executor, forwards harness activity,
persists source fingerprints and uses actual harness context usage. Generated
images retain the source per-update/per-file limits and are appended as the source
user image step for later model context. Resolved file roots and opened-file
identity checks additionally reject symlink escapes on Unix; source lexical
containment follows symlinks, so this is an explicit native security tightening.
Inline images accumulate across updates in their original order, including more
than four updates; the actual original collector is exercised by that regression.
The native adapter returns an explicit size error beyond256MiB of total encoded
images, rather than silently dropping pictures. The source four-image check only
limits each inline update and subsequent file collection, not the accumulated
inline result.

Fixture protocol checks cover status/models/usage/login/redaction, one warm CLI
across concurrent chats, retained tail-only turns, restart resume, changed-history
invalidation, pre-prompt refused resume, ephemeral close, source permissions,
unoffered-method denial, MCP trust/disabled-tool filtering, cancellation and
uncertain-prompt no-retry. The image fixture checks allowed/denied/symlink paths,
deduplication and reference stripping. No test uses a real account or paid request.

`scripts/smoke-native-antigravity.py` physically exercises the settings and two
chat turns, persisted fingerprints, shared CLI process and Ctrl+Q during a pending
turn; the owned PID must disappear. Captures/report live in
`visual/native/antigravity-smoke/`. Copilot's19 protocol tests and18 physical GUI
checks remain green after the generic extraction. Native settings layout still
differs from the Electron screenshot; the comparison gallery records that rather
than treating fixture behavior as full visual parity. Real official-account,
quota/billing and macOS/Windows runtime validation remain separate outstanding
verification, with no paid fallback or uncertain-effect replay enabled.

Latest Antigravity physical evidence:14 checks, including an actually rendered
fixture picture, slash suggestions, visible harness activity, End cancellation
and session close before a subsequent turn, and Ctrl+Q ownership cleanup. Source
binary hashes are captured separately in each report. A chat minimum-height fix
keeps activity/cancellation status visible after the conversation grows; generated
pictures reserve a bounded display height rather than collapsing to zero.
