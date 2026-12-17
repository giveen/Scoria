# Native review archives

`scripts/package-native.py` packages an existing executable. It validates its
ELF, PE or Mach-O architecture before writing a platform-labeled artifact. Linux
gets a tar archive with a `bin/scoria-gpui` executable, desktop entry and icon;
Windows gets a portable ZIP; macOS gets a ZIP containing `Scoria GPUI.app`
with executable permissions, bundle metadata and the existing application icon.
Each archive includes the project license, runtime instructions and a manifest
with the exact binary digest. A separate SHA-256 file covers the archive.
Reachable Cargo dependencies have their supplied license/notice files under
`third-party/` with an SPDX/authorship index. When a crate omits root license
files, its original packaged source is included to preserve source-level notices.
Metadata is resolved offline for the specified target; a cross-package invocation
requires a matching `--target`. Private path/git dependencies require explicit
distribution review instead of being copied implicitly.

The checked-in [`distribution-reviews.json`](../distribution-reviews.json) is a
closed review list for nonregistry dependencies. Its current single entry covers
only `regress` 0.12.0 from the public upstream commit
`95c04041cd9b30249961eb80d950102c29c9586c`. The full Cargo source URL/revision,
name/version, SPDX expression, repository, authors, declared license file and
notice-content hashes must all match. This is not a generic Git allowlist:
unknown revisions, Git sources and path dependencies still fail packaging.

That dependency's supplied [MIT notice](https://github.com/ridiculousfish/regress/blob/95c04041cd9b30249961eb80d950102c29c9586c/LICENSE-MIT)
and [Apache notice](https://github.com/ridiculousfish/regress/blob/95c04041cd9b30249961eb80d950102c29c9586c/LICENSE-APACHE)
are retained byte-for-byte. The reviewed Git path copies only the two approved
regular files, after checking their bytes against the review hashes. Additional,
missing, mutated, symlinked or directory notices fail. It never copies other
checkout files and never falls back to `crate-source.zip`. The third-party index
retains the exact source, revision, review entry and notice hashes; local Cargo
checkout paths are not included. Existing registry source retention remains
unchanged.

The manifest's source revision and dirty flag describe the checkout at packaging
time. They do not establish which source produced a supplied executable. CI builds
the executable immediately before packaging it from the checked-out commit.

```sh
python3 rust/scripts/test-package-native.py
rust/scripts/native.sh build --release
cargo +1.100.1 fetch --locked --manifest-path rust/app/Cargo.toml
python3 rust/scripts/package-native.py --binary rust/app/target/release/scoria
python3 rust/scripts/smoke-native-package.py rust/dist/Scoria-GPUI-1.6.2-linux-x86_64.tar.gz
```

Eleven archive/review tests cover all three platform layouts, checksums, bundle metadata,
executable permissions, binary preservation, and rejection of invalid/mislabeled
executables without publishing an artifact, plus dependency notice/source retention
and exclusion of unreachable/private dependencies. New review tests bind the entry
to Cargo.lock, exercise the real archive builder with reviewed Git metadata,
preserve both notices and their index, reject changed identity/metadata/notices,
reject unsafe review paths, and prove that private files/source ZIPs cannot be
distributed through the Git review path. These tests use synthetic executable
headers to inspect archive formats; they do not execute Windows or macOS code.

The real CLI metadata/notice gate was also exercised on 2026-12-17 using the
existing `/mnt/storage/.codex-builds/scoria-verified-target/debug/scoria` without
building or modifying that target. The supplied and archived binary SHA-256 was
`66e9ec26500fb79b245e6de0b9a84c66c6f633637a891a4bea63c975d851a743`.
The generated Linux archive had 655 dependency notice entries, was 47,125,175
bytes, and had SHA-256
`db1183537f71232d2b652176187b3036cda4af790edf884260ca438a7a6f890f`.
Its manifest recorded packaging checkout
`f4e33a19654dd2eb852af6ea807ddf09a5f5afc7` with
`source_dirty_at_packaging: true`. That is packaging-time provenance, not a claim
about which source built the supplied executable. The archive contained exactly
`LICENSE-MIT` (1,072 bytes, SHA-256
`3f8a05fc8617c5ce569fa5a4f2301cd847fe00fa011bdaa8f353fd55a2691a54`)
and `LICENSE-APACHE` (10,835 bytes, SHA-256
`e36d55837170195cdf934aa6a48c0ad6efba1bde3f5b4a1b9259c171d5aeb647`)
under `third-party/regress-0.12.0/`. The checksum sidecar, archived binary and
review provenance index were read back and verified. This is Linux packaging
evidence; CI still needs to execute the updated packaging gate on its other OSs.

The [Linux launch report](../visual/native/package-smoke/report.json) records a
real native binary extracted from its archive and launched from an unrelated
working directory, with isolated profiles on a private X11 display using software
rendering. It checks native help and captures the empty window, General, Providers
and Appearance settings. The [four original/native pairs](../visual/native/package-smoke/comparison/index.html)
describe visible differences; they do not prove full settings functionality or
visual parity.

CI builds and packages the native release executable for Linux, Windows and
Intel macOS, and runs its help command. Actual GUI/runtime verification on
Windows/macOS remains open. These are development archives: system libraries,
optional Chrome/CLI/media dependencies, installers, signing, notarization,
automatic updates and Electron profile/credential migration remain open.
No profiles, credentials, models, Node runtime or Electron files are bundled.

CI fetches the locked dependency set before the offline notice scan. Cargo's
[`--filter-platform`](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html)
filters the resolution graph; its metadata still describes all target packages.
The explicit fetch makes packaging work on a fresh platform runner as well as
an already populated development cache.

The initial Windows packaging job exposed legacy-codepage decoding of Cargo
metadata (`'charmap' codec can't decode byte 0x81`). Command output now uses
UTF-8 explicitly. A regression launches a real subprocess that emits UTF-8 JSON
while the caller's default text codec is forced to cp1252.
