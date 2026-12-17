# Native provider account figures

`app/src/accounts.rs` exposes `account(config, cancel)` and fixture/deployment
overrides through `account_with_options(config, options, cancel)`. It reads the
same account endpoints as Electron and never invokes inference, loads CLI token
files, or computes an account balance from local conversation spending.

Returned values preserve the source schemas:

| Provider | Native result |
| --- | --- |
| OpenAI | `{available, granted, used}` from credit grants, else `{spent30}` from the last 30 days' costs |
| Anthropic | `{spent30}` where the existing admin-scope costs report answers |
| DeepSeek | `[{currency, total}]` from `/user/balance` |
| OpenRouter | `{free, left, spent}` for the selected key |
| OpenCode Go | `{plan, used, limit, remaining}` from the allowance read |
| Copilot | `{premium: {used, total, remaining}}` only for an explicitly supplied GitHub token |

Missing credentials and unsupported providers return `None`. OpenAI tries its
costs endpoint when grants are unavailable; OpenCode Go only tries the legacy
usage path after 404. Optional/admin-scope denials return `None`. DeepSeek and
OpenRouter refusals retain an error status, with credentials redacted from both
the message and code. Invalid successful JSON is an error for those two providers,
rather than an authoritative empty balance or key account.

Copilot follows the original optional pasted-PAT flow: exchange the supplied
token at `/copilot_internal/v2/token`, then use the returned token for
`/copilot_internal/user`. The CLI-only sign-in path has no key to exchange and
returns `None`, without inspecting the CLI's credential files. Neither original
nor exchanged tokens appear in returned quota data or are persisted here.

HTTP requests reject URL credentials and redirects. Cancellation checks remain
active during headers and body reads, with a total 30-second deadline per request
and a 16 MiB JSON-body bound. Anthropic reuses its existing bounded/cancellable
adapter and its established deadlines. `AccountOptions` only injects a clock for
OpenAI's costs query. OpenCode requests preserve the source OpenGhost User-Agent,
including native OS release and Node-style platform/architecture names.

The reused Anthropic reader now matches source nullish `data ?? body` behavior and
its depth-first running addition order, including JavaScript integer-property
enumeration order. Subtree aggregation can change floating-point cancellation
when a report contains credits or adjustments; source counterexamples exercise
both behaviors.

`app/tests/accounts.rs` covers 29 actual-original JavaScript cases against owned
loopback HTTP fixtures. The unchanged source modules run with an in-memory HTTP
implementation; the Anthropic SDK constructor is isolated and never instantiated.
Native request paths, fallback counts and headers are checked, including exact
OpenCode User-Agent and Copilot token-exchange authentication. Other checks cover
malformed data, no-credential/no-network behavior, credential redaction, redirect
denial, cancellation latency, short total deadlines and response-size limits.

No test contacts a real provider account or makes a paid request. This evidence
characterizes account reads; it does not establish live balances, billing accuracy
of a vendor, or parity of other provider chat protocols. Root owns the Usage
screen's refresh, stale-credential invalidation and account rendering integration.
