# ask_user pure backend

`ask_user` ports the pure question and answer behavior in
`src/agent/ask-card.js`. It does not simulate a DOM, display a question or pretend
to dispatch the live tool. Composer cards, cancellation/notification delivery,
agent dispatch and persisted answer pills remain application integration work.

`clean(&Value)` returns `Vec<Question>` with Source's normalization rules:
inspect only the first four raw questions before filtering; collapse JavaScript
whitespace; fall back to the shortened header for a missing question; shorten
headers at 24 UTF-16 units; strip recognized recommendation suffixes; discard
multilingual Other prefixes only at a Unicode non-letter boundary; take four
remaining options and require at least two. `multiSelect` uses nullish fallback
to `multiple`, preserving explicit false and Source truthiness. No option
deduplication or extra truncation is introduced. Strings are plain display text.

The tool schema is recorded from the actual `AgentToolSchemas` factory. Its
description asks for headers at most 12 characters while the actual card's
cleanup permits 24 UTF-16 units; both Source contracts are preserved. Errors
`bad`, `message`, `side` come from `chat-helpers.js` ASK, and `cancelled` from
its TOOL_NOTES. `record-ask-user.cjs` executes original functions in a VM and
records their hashes, schema, regex patterns and all-skipped report in
`assets/ask-user.json`. It performs no inference or browser work.

`Answer` contains native choice indices and the user's own text. `given`,
`phrase`, `report` and `record` retain Source selection/text/skip wording and
choice order. The UI should use `words` when accepting typed text, preserve
multi-select picks beside text, and clear single-select picks when nonempty
text is typed. A single-choice pick clears typed text. The pure formatting
functions do not silently change supplied answers.

Native `validate_answers` rejects a deck/answer count mismatch and any choice
outside the question, including usize::MAX, before formatting or constructing
a persisted record. Raw JavaScript may throw on those malformed values; this
is a stronger typed application boundary, not a change to valid Source deck
semantics. Skipping every question remains valid.

Tests load the unchanged actual original AskDeck functions, adding only test
exports for the closed-over phrase/given functions. They compare 59 cleanup
cases, 25 answer combinations and the exact schema/error payload. Coverage
includes multilingual recommendations, supplementary Unicode letters after
Other, NEL/FEFF whitespace, explicit false versus nullish multi-select,
missing/scalar fields, limits and exact reports/records. A separate test rejects
malformed callback answers without indexing or partial record construction.

As elsewhere in the native port, Rust strings cannot represent an unpaired
surrogate produced by JavaScript slicing through an astral character. The
native header retains the longest valid prefix without adding a replacement
character. A raw Source UTF-16-unit oracle separately demonstrates this exact
difference at the 24-unit header boundary; aligned astral headers compare
exactly. This limitation remains explicit.

The proposed live callback is optional and application-owned: a request holds
clean questions, the captured chat/turn owner and the same cancellation token
as the agent turn; completion returns typed answers or a Source interruption
string. A question may wait indefinitely for the user. The waiter must cancel
and drop owned callback work on stop/quit, and owner-check completion before
persisting `{role: "asked", items: record(...)}`. The Source preflight order is
invalid questions → queued new message → unavailable composer. Side/helper
contexts without the supported callback return the Source side error and must
not open an unrelated main-window question. No live integration is implemented
by this pure unit.
