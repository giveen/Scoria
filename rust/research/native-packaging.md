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

Five archive tests cover all three platform layouts, checksums, bundle metadata,
executable permissions, binary preservation, and rejection of invalid/mislabeled
executables without publishing an artifact, plus dependency notice/source retention
and exclusion of unreachable/private dependencies. These tests use synthetic executable
headers to inspect archive formats; they do not execute Windows or macOS code.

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
