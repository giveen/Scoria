# Native response rate limits

The native path now carries a successful response's headers through its result
into the original `usage.rates` ledger, independently of whether token usage was
reported. The provider completion wrapper records the token delta and sanitized
rate rows in one store transaction. It does not count an agent's aggregate result
again or update the ledger for failed/cancelled partial responses.

Source owners are `desktop/openai.js:rateLimitsOf`, the private equivalent in
`desktop/openrouter.js`, the header block inside `src/settings/deepseek.js`, and
`src/ui/usage.js:rates`. These are exercised unchanged by the Node reference.

OpenAI/ChatGPT Responses and OpenRouter use the source duration/date reset rules.
DeepSeek accepts only unsigned decimal seconds and preserves its distinct
positive-before-rounding behavior: a reset of `0.1` appears as
`resetAfterSec: 0`; OpenAI/OpenRouter omit that field. The duration parser preserves
ordered day/hour/minute/second captures and their exact whitespace and numeric
rules. ISO date parsing handles reduced/minute precision, day rollover, `24:00`,
fractional milliseconds and timezone offsets; RFC HTTP-date forms remain supported.
Local timestamps follow the native timezone, choosing the first repeated clock
and advancing a skipped local clock using its preceding offset.

Native `HeaderMap` values are combined like Fetch `Headers.get`, so duplicate
numeric fields become comma-separated non-numbers rather than silently selecting
the first value. Missing/non-finite remaining fields produce no row. Remaining
and limit values retain JavaScript number coercion, including empty strings and
base-prefixed strings. Ledger cleaning preserves the original distinction between
a missing limit and explicit `null`, which `Number(null)` turns into zero.

The source Anthropic and Local/Basalt/custom engines do not capture these headers;
the port does not add rate figures to their results. OpenCode Responses routes
can inherit the shared Responses behavior when delegated there; its other source
routes do not produce rate metadata. The Responses wrapper explicitly gates
capture by original provider identity, so selecting `kind=responses` on a custom,
local or Basalt configuration does not accidentally add this behavior.

`Usage::record_response` saves each successful provider result once. Rates-only
responses create no token counts, request counts or fabricated start date. A new
rate set replaces that provider's previous rows; responses with no rates preserve
the last observation. Concurrent providers update independently without replacing
other providers, existing names/days, or unrelated ledger fields.

Validation:

- Two pure tests compare 67 header cases against all three actual source parsers
  and 10 rate-cleaning cases against the actual Usage class: 211 structured results.
- Six owned loopback/store tests cover JSON, SSE and Responses transport results,
  rates-only responses, once-only counts, provider replacement/no-header retention,
  source engines without rate capture, failure/cancellation preservation and
  concurrent provider updates.
- The existing 13 Responses tests and three Usage tests remain green.

No test contacts a real provider, reads real credentials or makes an inference
request outside owned loopback fixtures. Root owns the Usage screen's rate display;
this unit supplies its existing ledger schema and leaves its UI layout unchanged.
