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

This is partial Usage parity. Account balances/allowances and refresh are still
being ported. Native rate-header collection, usage peek, exact compact and localized
number/date formatting, chart hover/legend, animation, model/header styling and
connected-account state remain open. Preserved old rate metadata is not evidence
that new requests collect it. The original and native screenshots visibly differ;
neither screenshot metrics nor fixture totals establish whole-app parity.
