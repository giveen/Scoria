# Regress legacy JavaScript compatibility patch

Scoria's Rules use JavaScript regular expressions without `u` or `v`. Public
regress revision `95c04041cd9b30249961eb80d950102c29c9586c` incorrectly used
Unicode case folding for bracket classes, omitted legacy Canonicalize's ASCII
guard and full-uppercase expansion check, and accepted braced Unicode character
escapes without the Unicode flag. See [upstream issue 216](https://github.com/ridiculousfish/regress/issues/216)
and [ECMAScript Canonicalize](https://tc39.es/ecma262/#sec-runtime-semantics-canonicalize-ch).

The maintained patch retains the existing Unicode-mode paths and fixes legacy
literal, class and backreference matching. Braced character escapes become legacy
identity escapes; the separate named-capture identifier parser still accepts
Unicode escapes. The published simple-uppercase table remains authoritative;
Rust's full uppercase iterator detects expansions that legacy Canonicalize must
leave unchanged. This is tested against Source's actual Rules API, including all
cased BMP scalars, long s, dotless i, Kelvin sign, Greek expansions, negated
classes, word boundaries, backreferences and malformed/quantified escapes.

The complete public GitHub archive was checked file-for-file against the exact
Git revision before extraction: 55 unchanged baseline files, archive SHA256
`3af544e7383801574f8f1b73a94b3439608d7d6d0ffa65c70353e702046bfc0e`.
[regress-provenance.json](regress-provenance.json) inventories every baseline
file. [The maintained patch](patches/regress-legacy-canonicalize.patch) binds the
two implementation files, upstream tests and added Cargo revision metadata.
Both original licenses are retained verbatim. Cargo uses a path override of the
exact Git dependency; the previous exact Git review is retained for its original
notice-only packaging regression fixtures.

Three upstream test groups previously expected braced escapes without `u`.
The Unicode-escape group now supplies `u`; folding groups use fixed-width escapes
to retain their legacy-mode coverage. No Source oracle expectations were relaxed.
The dependency suite passes with Scoria's `std,utf16` feature selection (including
262 Test262 and 154 Unicode-mode cases). Rules retain their existing size, budget,
deadline and cancellation guards. This change makes no additional UI parity claim.

Packaging admits exact public GitHub revision archives alongside exact crates.io
archives. It still checks the complete reconstructed original tree, maintained
file hashes, manifest/patch hashes, dependency metadata, revision and notices;
mutable branches, mismatched repositories/revisions, private file URLs and
unreviewed source files are rejected. Git text conversion remains disabled for
all vendored bytes.
