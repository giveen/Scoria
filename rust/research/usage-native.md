# Persisted native usage

The native Usage screen reads and updates the original version-one `store/usage.json`
ledger. It counts each successful provider request at the transport boundary,
including intermediate tool steps and inherited summary options. It does not
rebuild totals from saved conversations, count an agent's aggregate twice, or
interpret Antigravity context usage as billed tokens. The ledger retains original
day/model keys, input/cache/write/output/request arrays, names, first-count time,
rates and unknown metadata. Atomic store updates merge independent peer deltas.

The screen has today/7-day/30-day/all-time totals, daily stacked bars, calendar
month navigation and provider/model breakdowns. Calendar subtraction uses local
dates rather than fixed hours across clock changes. Original labels load from
the seven dictionaries. Clear transcript text is never added to the ledger.
Malformed version-one counts produce an error and remain untouched. A failed
counter write does not discard the successful model answer; the provider result
carries a native usage error for display. Numeric-string/malformed provider
counts are rejected rather than following JavaScript's string concatenation.

Evidence:

- `tests/usage.rs`: actual original `src/ui/usage.js` evaluation covers cache
  fallback/clamping, zero/negative counts, provider filtering, daily/model/period
  totals, persisted names and retained unknown data. A concurrent eight-writer
  fixture merges 200 requests. A real loopback tool turn then provider refusal
  verifies the completed step stays counted once after the later failure.
- `scripts/smoke-native-usage.py`: real native period/model rendering, month
  controls, unchanged original ledger before requests, one loopback provider
  request, exact persisted count and restart. Reports pin their binary hashes.
- `visual/usage-comparison/index.html`: actual original UsageSettings rendering
  of the same public ledger and calendar-month buttons beside native captures.

Account balances and allowances now use the [native account adapters](provider-accounts.md),
the existing ChatGPT limits adapter and Antigravity's CLI usage reader. The view
refreshes configured providers on entry and every minute while visible, and offers
a manual Refresh action. Optional/admin-scope refusals stay quiet as in the source;
previous figures are retained only for the same credential generation. Changing
a key or signing in/out invalidates caches across native peers and cancels pending
queries. A real GPUI-entity test delivers out-of-order results after another peer
changes identity; old money cannot replace or hide the new result.

`visual/native/usage-accounts-smoke/report.json` records eleven physical widget,
Escape and manual-refresh checks. `visual/usage-accounts-comparison/index.html`
contains eight actual original/native account views. Both use the same bundled
public result fixture; these captures never query vendor accounts. The separate
backend loopback tests exercise transport, authentication, denial and cancellation.
Native fixed currency codes/two-decimal output and ISO dates still differ from
the source's Intl formatting, and account-card layout remains visibly different.

This is partial Usage parity. Live account/platform validation, native rate-header
collection, usage peek, exact compact and localized
number/date formatting, chart hover/legend, animation, model/header styling and
connected-account state remain open. Preserved old rate metadata is not evidence
that new requests collect it. The original and native screenshots visibly differ;
neither screenshot metrics nor fixture totals establish whole-app parity.
