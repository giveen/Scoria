# Plans and proof backend

The native `plan` module ports the pure behavior of `src/agent/agent-plan.js` and
`src/agent/plan-proof.js`. It does not register a tool, run a command, contact a
model, read a project or render a plan island. Those application integrations
are separate remaining work.

`plan::apply` accepts the prior JSON plan, tool arguments, observed work/check
context and an injected millisecond clock. It returns the original Source
`{plan, text}` contract: null means refusal and leaves the caller's state intact.
Successful changes preserve unknown plan/step fields, except a fresh start,
which replaces the plan as Source does. Start, done, drop, add and wait include
Source count/name/proof checks, insertion, answered-last-step text and check
failure guards. Invalid structural input returns an error rather than a panic.
The inspection, answer, seen and saw helpers retain Source behavior, including
idle tool exemptions and command/check observation. The existing ECMAScript
engine handles check, hollow-proof and file-kind regexes without Rust Unicode
case-fold differences.

`proof::Journal` is the typed active/watching journal: begin resets it; note
assigns sequence numbers and keeps the last 600 entries; closed advances the
step boundary and clears per-step presentation memory while preserving shared
evidence. Persist all five public fields together. Do not create a journal for
an inactive plan merely to start observing it.

`proof::read` translates completed tool observations; `changes` translates an
already-owned filesystem diff. Neither executes the described tool or resolves
paths itself. The caller supplies the validated path mapper. Source facts,
move matching, strongest-two evidence, source/quotation audit, file URLs and
judge messages are included.

`proof::gate` implements the complete Source proof decision: code/check
freshness and failures, test reminders, document facts/readback/PDF pictures,
command-created/moved/removed files, browser failures, owned-project preview
and console/shots, final-document sources and judge, evidence ranking and
per-step/shared repeat suppression. Missing optional readers are skipped and
reader errors use Source fallbacks. A failed glimpse remains a hard refusal.
Ordinary proof is data, never authorization to read a path or open an origin.

The caller supplies a `ProofIo` implementation for project, facts, pdf, servers,
glimpse and judge. `has` advertises available callbacks and `call` returns the
owned future. Callbacks must validate application ownership/private path and
origin policy independently. They must cancel and reap their work when dropped;
the gate does not spawn or detach them. Project/servers receive null, facts/pdf
receive a path, glimpse receives `{url, shots}`, and judge receives document
facts. `GateContext` requires the caller's cancellation flag and deadline.
The gate checks both around awaited callbacks, polls pending callbacks every
10 ms, propagates cancellation/deadline errors and commits presentation state
only after a completed decision. This is an explicit native lifecycle
strengthening: the original pure JavaScript gate has no cancellation argument.

## Evidence

`rust/scripts/record-plan.cjs` evaluates the unchanged original modules in a VM
and records their prompt templates, constants and source hashes in the two
`rust/assets/plan*.json` assets. It does not invoke inference or IO callbacks.
The test oracles load the actual original modules rather than the recorded
assets or a rewritten JavaScript model.

Focused tests cover 168 Source plan state/text cases, 141 observation,
journal/presentation/source-audit cases, and 52 gate scenarios with 160 actual
gate calls. Gate fixtures check exact decisions, retained state and callback
arguments across repeated attempts, changed files and closed/reset boundaries.
All Source strings are compared exactly; copied JSON numbers are compared with
JavaScript's single Number semantics (0.0 and 0), without weakening string or
object comparisons. A separate owned-pending-callback test covers pre-cancel,
mid-callback cancel, deadline and waiter-drop, proving future destruction and
unchanged journal state. No real commands, files, browser sessions or models
are used by the callbacks.

JavaScript can create an unpaired UTF-16 surrogate when it slices a string
through an astral character, or spreads its individual UTF-16 units into object
properties. Rust strings/JSON cannot represent that value. At slice boundaries
the native implementation retains the longest valid prefix without inserting
a replacement character. Ordinary Unicode and aligned astral fixtures are
tested. This representational difference remains explicit; no full rendered
Plans or application lifecycle parity is claimed by this backend unit.

A separate Source-code-unit oracle demonstrates the unpaired-surrogate case:
Source's 597-unit document excerpt ends on a high surrogate, while native keeps
the preceding complete character and adds the same ellipsis. The test asserts
that exact difference and absence of a replacement character.
