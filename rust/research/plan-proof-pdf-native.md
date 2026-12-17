# Actual PDF plan proof

The original `desktop/pdf.js` helper and `desktop/proof.js` facts reader are run
unchanged under Electron with a disposable home/profile/session/cache, a private
software display, and poisoned DBus endpoints. The native example uses the real
`proof_io::handler`, installed Poppler converters, and a capture-only judge
callback that records observed facts without making an inference request.

The corpus contains a three-page text PDF, two pages with multiple paragraphs,
a document with a picture-only middle page, a wholly picture-only PDF, and a
`.pdf` file containing non-PDF bytes. PDF bytes are generated using the same
catalog/page/font/stream/xref construction as the existing native attachment
test. Both actual readers observe the same owned file bytes.

Two source-backed gaps were fixed:

- `pdftotext -nopgbrk` inserted blank lines between pages which the original
  viewer joins with one newline. Keeping form-feed page delimiters until each
  nonempty page is trimmed and joined preserves intra-page paragraphs and skips
  blank pages in the extracted text. Facts/text/excerpt now match the Source for
  all three textual corpus cases.
- Source's optional `io.pdf` catches unreadable/rendering failures, returning no
  page pictures. A non-PDF file first produces the explanatory unreadable-document
  refusal and then closes with `by:seen` if nothing changed. The native reader
  previously repeated a fatal picture error. It now follows the Source fallback.
  Project/private admission errors and cancellation remain fatal. Explicit total
  read/output bounds use a typed `ReadLimit` and are never converted into an
  unreadable fact or missing-picture success.

The actual reader/gate harness passes 50 checks: page counts, all nonblank page
text, facts/word counts, first-two-page labels, first explanatory refusal, and
second completion evidence agree in this corpus. The thirteen focused core
tests include typed PDF overflow, private-path refusal, owned process reaping,
and the unreadable-document regression. The existing pure proof/live-plan tests
and all-target Clippy pass as well.

Page rendering remains explicitly different: the original Chromium viewer
captures 1363×906 pixels for these 300×200-point pages, while native Poppler
renders 1400×934. The Source viewer's clip and the Poppler page raster are different
renderers. Manual inspection also shows a material font substitution: the fixture
declares the standard PDF `/Helvetica` face; Source shows a sans-serif face while
native Poppler shows serif glyphs in this isolated environment. The exact
substituted native font family has not been established. This is an open document
appearance gap beyond cropping, rather than rasterization-only variation.
Identical crop/font/antialiasing is not claimed. The eight Source/native
page pairs in `visual/native/plan-proof-pdf/index.html` are unmodified JPEGs, with
dimensions, full hashes and exact source/native pins in `comparison.json`.
`fullParity:false` is retained. This corpus does not establish every PDF font
encoding, layout or protected-document behavior.

Reproduce with `cargo +1.100.1 build --example proof-pdf-fixture`, then
`python3 rust/scripts/smoke-proof-pdf.py` and
`python3 rust/scripts/compare-proof-pdf.py` from the repository root. The capture
script supports `SCORIA_PROOF_PDF_BINARY` to pin a verified fixture binary and
`SCORIA_PROOF_PDF_OUTPUT` for a separate evidence directory. Production sandbox
defaults are unchanged; only the owned Electron test receives `--no-sandbox`.

Independent review rebuilt the selected combined checkpoint over `c00b795`.
The fixture SHA-256 is
`fe2830da06c1412e7a3dd497c8f2eb8c4523c6025b8910e66b6222aedd233547`;
all 50 actual PDF checks passed. The eight-pair gallery was regenerated from
this run. Raw-frame inspection confirmed the disclosed crop and sans/serif
differences; structural and proof-gate matches do not establish visual parity.
