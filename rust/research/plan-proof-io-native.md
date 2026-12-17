# Native plan proof observations

The native `proof_io::handler` runs the existing pure proof gate on the model
worker, using the shared command runtime. It supplies actual project and document
observations rather than empty placeholder results. This is the read-only IO
layer; plan persistence and the live plan UI belong to `agent/plan.rs`.

Owning Source:

- `desktop/proof.js` (project/facts/Office/preview admission), SHA-256
  `648886419531c088c27c36221696e9497ddc26a3ea440261a5f857a4e7aa4c26`.
- `src/chat/chat.js:3561–3592` (conversation-owned servers, first two PDF pages,
  optional resolved-model judging), SHA-256
  `44c360873e6d57686853fb34340a69ab270dc1b875fc9d2a6db43e8128cefc9f`.
- `src/agent/plan-proof.js`, SHA-256
  `4f0b4c60125b94f11b807b04dffcf99e5e9c64a46725d1b26121d22879a17beb`.

## Implemented reader behavior

Project checks preserve the Source package-runner priority and script order,
ignore npm's initial failing placeholder, recognize Python/Rust/Go/Make checks,
and search for test names within the Source depth/entry limits. Nothing executes
those project checks. Private roots and escaped physical aliases are excluded.

Document facts preserve the 30 MiB whole-document limit, text/binary detection,
CSV rows, Markdown/HTML headings, XML entities, Unicode word counting, 12 headings,
and 1,200/12,000 UTF-16-unit excerpt/text budgets. Office central-directory readers
support stored and deflated DOCX/DOCM/PPTX/PPTM/XLSX/XLSM parts without extracting
archive paths. Each uncompressed part is bounded at 20 MiB, including archives
with a false declared size. All observations together have an explicit 256 MiB
read/decompression budget. Exceeding it reports an error instead of silently
dropping work. UTF-16 boundaries reuse the existing plan prefix helper: Rust
cannot retain a lone half-surrogate; it excludes that incomplete scalar rather
than inserting a replacement character. Numeric entities preserve valid surrogate
pairs, including pairs split across entities and Word text runs. A numeric value
above `0x10FFFF` makes the document unreadable, matching Source's caught
`String.fromCodePoint` RangeError. An isolated surrogate entity is excluded because
Rust cannot represent it; the oracle records that difference explicitly.

PDF text/page conversion uses the existing contained `Commands::capture`
lifecycle with fixed Poppler argument arrays. User documents are read only;
converter output goes to a uniquely owned temporary directory, bounded and
removed on return/drop. The first two pages carry Source `Page N of name` labels
and JPEG data URLs, capped at 1,400 pixels per side. Poppler and Electron's PDF
viewer are different renderers; identical rasterization is not claimed.

Every read checks both the borrowed gate cancellation flag and the owned turn
flag/deadline. Async callback futures are dropped on cancellation/deadline.
`Control::blocking` provides a joined scoped cancellation/deadline relay for
existing cancellation-aware synchronous native readers. Providers which internally
enter Tokio must instead use the existing owned `rule_app::complete` future:
calling such a provider directly inside the proof runtime would nest `block_on`.
No detached
`spawn_blocking` work is used. A gate error restores the previous journal;
ordinary refusal retains the Source observation-cache behavior.

## Callback integration contract

`Callbacks` contains optional typed `servers`, `glimpse`, and `judge` native
callbacks, each receiving owned JSON arguments and `Control`. These callbacks
are app-selected functions; model JSON cannot supply code. A callback must own
and stop/reap the effects it starts when its future is dropped.

`servers` may return only actual live servers belonging to this conversation.
With no supplied registry, there are no app-owned servers; no host-wide scan is
performed. `glimpse` is always advertised, and a missing renderer returns an
explicit failed preview so the Source gate refuses a required preview. The
admission helper accepts only loopback HTTP(S) or a physical HTML file within
the project and outside private data. HTTP fetch is not a rendered preview.
`judge` is advertised only when installed; null/errors retain the Source's
best-effort judging behavior. The caller must capture the resolved model and
credentials off the UI thread, use the Source tool-free 400-token judge request,
and keep it out of a retained CLI tool session.

The real owned browser preview, app-owned server registry callback, and live
resolved-model judge integration are separate caller work. This initial core
does not claim those callbacks are implemented merely because the interface is
present.

## Verification

The initial core froze eleven tests; the real-PDF follow-up adds two regressions,
so `cargo +1.100.1 test --lib proof_io::tests` now exercises thirteen. The unchanged
`desktop/proof.js` is loaded by `tests/support/proof_io.cjs`; only Electron and
the PDF service are inert, and no preview/PDF call is made through that oracle.
There are 43 equal Source comparisons: twelve text/Office facts, eight project
cases, one forged-size archive, three metadata facts, twelve preview admission
URLs, six numeric-entity/split-Word-run facts, and one unreadable PDF. A further Source UTF-16-unit
observation records the isolated-surrogate representation difference.

Owned converter fixtures verify first-two-page argument arrays, JPEG labels,
temporary cleanup, cancellation, output overflow, and that each recorded owned
converter PID has been reaped. Other tests verify private aliases, total budget,
missing-renderer hard refusal, cancelled journal retention, future drop, and
scoped relay cleanup on deadline and unwinding. Fixtures use only private
temporary directories and local processes; no account or inference request is
made. All-target Clippy with `-D warnings` passed during this core implementation.

The follow-up [actual PDF comparison](plan-proof-pdf-native.md) uses the real
unchanged Electron viewer, not the inert PDF oracle service. It corrects page
boundary whitespace and optional unreadable-page fallback, while retaining typed
resource-limit errors. The initial frozen core evidence is kept separately.

The independent combined checkpoint includes that PDF follow-up and passes the
full Rust suite, all-target Clippy with `-D warnings`, formatting and Windows GNU
all-target checking. Thirteen focused reader tests and the retained actual-Source
oracles exercise the final reader behavior. Live-plan and renderer integration
evidence is recorded in their own reports with exact binary hashes.
