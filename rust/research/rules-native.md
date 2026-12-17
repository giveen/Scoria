# Native Rules port

The original Rules feature enforces application-side behavior at 17 agent events.
The older native string-list settings merely add prompt text; they do not replace
the source hook engine. Full Rules behavior and its settings editor remain open.

The native core implements handler-result interpretation, prompt verdicts,
result merging, matching, schema validation and imports. It preserves exit-2 event behavior, failure handling,
legacy/current permission responses, updated inputs/outputs, context and display
messages, Stop/impossible verdicts, and deny-over-ask-over-allow precedence.
Handler and verdict text is bounded by the source 10,000 UTF-16-unit limit.

One differential test runs 2,868 cases against the unchanged original Rules
methods across all 17 events. It covers successful/error/timed-out replies,
malformed JSON, plain text, permission responses, verdicts, long Unicode text and
three-result merge combinations. The oracle decodes stdin as streaming UTF-8 so
a multibyte character split between pipe chunks cannot corrupt fixture data.

These interpretation APIs are a backend foundation. Separate storage and handler
modules now provide exact-content project trust and bounded command/HTTP execution
with owned cancellation; see `rules-backend.md`. Live agent event hooks, prompt
execution, journals, composition/adaptation and the complete editor remain open.
Native strings replace a lone surrogate created at a UTF-16 cut boundary with
the replacement character; full invalid-surrogate round trips remain unverified.

Matchers cover conditions, permission patterns, shell parts and event
applicability. Two tests compare 9,171 cases with the original
methods and separately require explicit errors for cancellation, deadline,
oversized input/pattern and catastrophic-backtracking exhaustion. Exhaustion is
never represented as a false match. Compiled expressions have a 128-entry cache;
patterns are capped at 8,192 UTF-16 units, inputs at 1 Mi units and individual
searches at 100,000 backtracks. A matching phase has a five-second default
deadline and at most 64 conditions per rule. Runtime integration must propagate
these errors before allowing a tool effect.

The existing Rust regex crate cannot implement the source's lookaround,
backreferences or pre-Unicode JavaScript matching. The new engine is
[regress, pinned to upstream commit 95c04041](https://github.com/ridiculousfish/regress/tree/95c04041cd9b30249961eb80d950102c29c9586c).
Its unreleased budgeted UCS-2 API preserves no-`u` UTF-16 semantics and returns
budget exhaustion distinctly. It adds only the already-used memchr dependency.
The flags and limits are explicit; no JavaScript runtime is embedded.

Characterization also caught `String(2.0)` being rendered as `"2.0"` in the shared
native value helper, and JSON numeric property ordering/number notation differed.
[ryu-js 1.0.3](https://docs.rs/ryu-js/1.0.3/ryu_js/) now supplies the ECMAScript
number conversion. A separate builtin-JavaScript differential checks targeted
values plus 512 deterministic binary64 candidates, nested arrays, escaping and
integer-key order. Rules' JSON fallback matching uses this serializer. This
changes value coercion only; source behavior is the reference for regressions.

These matching APIs remain a backend foundation until the storage, trust and
handler modules are connected to agent event hooks. They do not make the existing
native Rules page an enforcement engine.

The schema/import unit records the original event/action/operator tables and
checks 924 cases for issue codes/text, Claude hook imports, pasted native rules,
model-generated rule normalization and greedy JSON extraction. Imported rules
receive new opaque IDs; handler options and source metadata are preserved while
Claude's `if`, `statusMessage` and `once` wrappers are interpreted as the source
does. Binary64 numbers are compared exactly as JavaScript Numbers, without a
float tolerance. The matching corpus now has 9,171 cases, including legacy array
property-key coercion and the distinction between coercive property lookup and
strict comparisons for command/path handling.

Native schemas accept only source-defined event/operator names, excluding
inherited Object prototype properties. Invalid-surrogate string spread/cut
round trips remain unverified. These core APIs still need the live Rules editor,
composition callbacks, live storage/trust service and all agent event hooks.

History preview compares 480 cases against the original `past` function: messages,
Stop summaries, all four tool events, duplicate tool results, failure prefixes,
rule-free tools, malformed call arguments, matcher/condition filtering, path
mapping and timestamp ordering. It takes already-loaded histories and cannot
execute actions. The caller must select the last seven days and exclude protected
chats. Cancellation, deadline and a 100,000-entry/step/call limit abort the preview
with an error, without returning partial matches. The settings trial UI and its
safe history loader are still pending.
