# Native local/custom inference

Normal Local, Custom and Basalt chat requests now use the `desktop/local.js`
contracts. Ollama uses its native `/api/chat` NDJSON protocol, including the resolved
input window as `options.num_ctx` on every tool turn. Tool arguments become objects;
tool replies name their tool with `tool_name`. Embedded image bytes go in `images`
without the data-URI prefix, and unsupported pictures retain the source placeholder.
The other services use Chat Completions SSE, source message conversion, Qwen hybrid
budgets/tier mappings and server-specific thinking options.

Discovery and inference share the source address-kind/base caches. Custom tries the
unversioned address first, then `/v1` only for 404/405, remembering what answered.
Bare addresses pass the same validation before the UI saves a question. Local and
Basalt never send a configured key as Authorization; Custom uses its optional Bearer
key. Basalt retains `x-session-id` and `x-session-conversations: 1`. Redirects and
environment HTTP proxies are disabled, matching the original direct Node requests.

Requests use a connection of their own and a twenty-minute **idle** timeout, without
a total deadline that cuts off slow prefill. Cancellation interrupts headers/body
waits and is checked between buffered lines. A canceled request does not invalidate
the next request or another owner. Inference starts no model process and performs no
system power or desktop operations.

The ordered source HTTP400 retry removes only a rejected tool/picture/thinking
capability. Refusals expire after ten minutes and use the source server/model key.
Compatible services rejecting only `none` retain their other thinking levels;
Ollama preserves its original boolean-caller behavior. Successful retried requests
notify the app immediately through an opaque app-owned callback, including an
intermediate agent request whose final reply is no longer stale. The catalogue
bridge applies those refusals and refreshes under the shared generation guards.

SSE and NDJSON preserve reasoning/content/activity events, complete tool fragments,
reported usage, typed status/code/message errors, malformed-line handling and
terminal UTF-8 decoding. Length-limited calls are dropped. As in the original,
`content_filter` retains complete calls for ordinary dispatch: app-owned Ask/Auto/Full
decisions, valid arguments and independent workspace/private-store guards still
apply before effects. Invalid/incomplete arguments never acquire execution rights.
Native validation bounds a stream line to 4MiB, combined answer/tool data to 64MiB
and call indices to 256; oversize input fails explicitly.

Existing native compatibility remains separate from the source stream contract:
successful non-stream `application/json` replies retain their raw usage envelope
(including direct cached/written-token fields), and explicit
native Responses/Anthropic profiles retain their existing adapters. Error JSON
remains an error. These extensions do not replace the source SSE/NDJSON checks.

Eight core tests include **272 unchanged-source builder cases** and **21 real HTTP
scenarios** comparing the unchanged original module with native requests, headers,
events, results and errors on owned ephemeral loopback peers. Generated call IDs are
normalized as opaque identifiers. Cases cover ordered refusal/reuse, quiet versus
general refusal, fallback-base reuse, Basalt sessions, UTF-8 splits/BOM/truncated
tails, mid-stream errors, early EOF, length/content-filter calls and quota codes.
Additional owned-agent cases prove approvals, malformed/incomplete arguments and
private/outside guards; a summary request proves its explicit writer window196608
reaches Ollama without tools. Slow-header cancellation and bounded-input cases use
no model engine or GPU.

`scripts/smoke-native-served.py` drives the real GPUI app on private Xvfb/lavapipe
against an owned Ollama-shaped HTTP peer. Its cached source-format model record has
context131072 and limit262144; this tests the actual sender, not a hardware model or
real account. Thirteen physical checks cover the bare address, wire num_ctx, absent
Authorization, real function approval/effect/tool-name handoff, second connection,
Stop during headers, a subsequent turn and reported usage. Four native frames and a
compact wire audit are in `visual/native/served-inference-smoke/`.

The final thirteen-check report has SHA-256
`c80d8806ae4261eb51491cce60a2b2085f7d622edeb8d99d4e84ecea6e440e6b`;
its pinned executable is
`00d03f7fc4aafe0741ebf919527be417848cd6a04b9f446b8cf3a6149d78635b`.
The eight core tests, forty-two agent/backend/compaction regression tests,
all-target Clippy and Windows GNU all-target cross-check passed. The Windows check
still reports existing unsupported-platform UI/dependency warnings.

Linux interaction checks and Windows GNU cross-compilation do not establish native
Windows/macOS interaction or real Ollama/LM Studio/llama.cpp/Basalt service behavior.
The broader agent UI, live common-provider reasoning presentation and external-file
execution scope remain separate required work; this unit does not claim the full
Electron port is complete.
