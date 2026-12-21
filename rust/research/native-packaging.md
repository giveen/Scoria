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
closed review list for nonregistry dependencies. Its Git entry covers only
`regress` 0.12.0 from the public upstream commit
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

Two explicit `reviewed-vendored` entries additionally cover only `gpui` and
`gpui_platform_linux` 0.3.0 at canonical repository paths
`rust/vendor/gpui` and `rust/vendor/gpui_platform_linux`. Cargo reports a null
source for a path patch; null is accepted only for an exact reviewed name/version
whose manifest is at that specific owned canonical path. Another checkout,
private path, symlink, version or package does not inherit this review. SPDX,
repository, authors and declared license file must still match exactly.

The public source archives were read directly from checksum-verified crates.io
cache files, not a mutable registry source directory. Their hashes are
`92c8921628e3982138048a3f759d156040a440ca299c99977a8472e4c311035c`
and `661f1ddbc3dd778f083f4bdffc931dfc13ad02c6d4c1b6b434c4b85dbcf12f51`.
The 172 published GPUI files and 33 published Linux-backend files were compared
byte-for-byte against the vendor trees. Exactly three GPUI paths (one new) and
one Linux path differ. Applying the maintained patch to fresh owned extracts
reproduced both vendor trees byte-for-byte. Its reviewed SHA-256 is
`5c4595cdcdd174d1a519b200091050ee61f75f80e13476a132fd803189326e79`.

Final preflight review also rejects a nonfinite or negative *requested* client
inset with installed constraints before resolving server decorations to zero.
This prevents the frontend from retaining an invalid request hidden by server
decorations. The same helper protects backend decoration-context assignment;
windows without installed constraints preserve their original behavior.
The earlier interactive/package captures below precede this narrow validation
correction; their pinned binary hashes remain historical evidence.

Each review pins the published archive URL/checksum, original published file
inventory digest, upstream VCS revision, existing provenance-manifest checksum,
patch checksum, and before/after hashes for those exact patched paths. Packaging
hashes every actual source file, verifies the reviewed patched bytes, substitutes
only the approved original hashes, and checks the resulting original inventory.
The inventory digest is SHA-256 over the sorted compact ASCII JSON map of
relative POSIX file names to SHA-256 content hashes. Extra private files,
missing/mutated published files, modified patches/provenance, symlinks and
changed revisions fail before an archive is published. No checkout source ZIP
fallback is available for this route.

Only the explicit reviewed notices are copied. Both crates retain their exact
`LICENSE-APACHE` (SHA-256
`752daf2fb234ca4a1fa372c073fe127f44b7b90fd2529ae44273a64f9d53da7a`).
GPUI also retains the published nested
`examples/image/color.svg.LICENSE`, including its Lucide/ISC and Feather
attribution (SHA-256
`15baa9f3b16f68361ba3c9779e8051b079844d2013ee7a0a177662e86caa38b3`).
The third-party index records the exact reviewed provenance and repository-relative
paths; local Cargo checkout paths and other source files are not distributed.
The previous exact Git review and registry source-retention rules are unchanged.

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

Sixteen archive/review tests cover all three platform layouts, checksums, bundle metadata,
executable permissions, binary preservation, and rejection of invalid/mislabeled
executables without publishing an artifact, plus dependency notice/source retention
and exclusion of unreachable/private dependencies. New review tests bind the entry
to Cargo.lock, exercise the real archive builder with reviewed Git metadata,
preserve both notices and their index, reject changed identity/metadata/notices,
reject unsafe review paths, and prove that private files/source ZIPs cannot be
distributed through the Git review path. These tests use synthetic executable
headers to inspect archive formats; they do not execute Windows or macOS code.
The five vendored suites additionally validate both real checked-in vendor trees,
exercise the archive builder with an isolated synthetic public tree, preserve
the nested notice, and reject unreviewed paths/identity/metadata, symlinks,
changed revisions/archives/provenance, mutated or missing source/notices and
extra private files. The app now activates these exact two path patches while
retaining the published 0.3.0 version constraints. Only their registry source and
checksum lines leave Cargo.lock; no other locked package changes.

The [activated vendor package report](../visual/native/vendor-package/report.json)
records a real offline target-filtered Linux package run with both reviewed path
dependencies. Its 655 notice entries include exactly the three approved GPUI
notice files; their bytes, provenance index, absence of a vendor source ZIP,
archived input binary and checksum sidecar were read back and verified.
The final archive is 48,240,678 bytes, SHA-256
`68690d137683116016828b7dbc46a734701e6eba407e360058e1ce4ed650e3c0`;
the input/archived binary is
`2e2795e5443d5890bb75147c15ab8a8341d3b119c84fc30a47f89ac98d5362b2`.
Packaging-time checkout was `8a477fa8fbad2180514dbdfa351d0bb226354966`
with `source_dirty_at_packaging: true`. This is real-path notice-gate evidence;
it does not assert that the committed HEAD alone produced that working-tree
binary or establish Windows/macOS runtime behavior.

The ordinary Scoria window now calls the reviewed public Wayland minimum API
in logical client units. Errors propagate to the existing success-only size
cache. The two real app reports under `visual/native/wayland-size-smoke*` pass
22 checks across device scales 1 and 2, with actual shortcuts, interactive shell
resizing at 80/100/125/200%, one owned toplevel and graceful exit. They use the
same binary hash as the final package, private profiles/HOME/D-Bus/compositor,
strict owned-CLI admission and a Lavapipe-only driver environment.
This integration passes no application maximum. It does not establish Quick
fixed-card/refit, tray, positioning or complete Wayland parity. The separate
24-check vendor prototype covers fixed maxima and fullscreen/maximized behavior;
the retained-object backend regression covers changing scale/inset/tiling and
failed-context retention, and the frontend test checks atomic inset rejection.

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

CI builds and packages the native release executable for Linux, Windows and Intel macOS, runs its help command, and verifies each generated release manifest. Actual GUI/runtime verification on Windows/macOS remains open. These are still unsigned development archives: system libraries, optional Chrome/CLI/media dependencies, real platform installers (DMG/NSIS/MSI), code signing, notarization and Electron profile/credential migration remain open.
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

## Installer aids and release manifests (2026-12-19)

Each archive now carries per-user install and uninstall aids with an explicit
destination and no privilege escalation:

- Linux: `install.sh` / `uninstall.sh`. Default payload is
  `$XDG_DATA_HOME/scoria-gpui` (falling back to `$HOME/.local/share/scoria-gpui`),
  launcher symlink is `$XDG_BIN_HOME/scoria-gpui` or `$HOME/.local/bin/scoria-gpui`,
  with a desktop entry and 512px icon. Both accept `--prefix` and `--bin-dir`.
  The scripts reject relative paths, `/`, `$HOME`, symlinked destinations,
  unrelated launcher paths and unrecorded prefixes. Uninstall removes only paths
  under a prefix containing the `.scoria-install` marker with the exact app id,
  plus a launcher symlink that resolves to that binary and a desktop entry whose
  `X-Scoria-Install` line names that prefix. It never removes user chats or data.
- Windows: `install.ps1` / `uninstall.ps1`. The installer stages into a sibling
  temporary directory, validates an existing destination manifest before
  replacing it, rejects reparse points in archive inputs, creates Start Menu
  (and optional `-DesktopShortcut`) links, and installs under LocalAppData by
  default. Uninstall verifies the Windows manifest and removes only the install
  directory and its shortcuts; `-RemoveData` is explicit. These scripts have not
  been executed on a Windows host in the current workspace.
- macOS: `install.command` / `uninstall.command`. The installer copies the app
  bundle through a staging path into Applications (or `--applications DIR`),
  refuses to replace unrelated destinations and supports `--replace` only after
  checking the existing bundle id. Uninstall verifies `com.scoria.app` before
  removing the bundle; `--remove-data` is explicit and defaults off. These scripts
  preserve archive executable permissions but have not been executed on macOS in
  the current workspace.

`package-native.py` also writes a deterministic `<archive>.release.json` sidecar
next to each `.sha256` file. It records archive size/digest, binary path/digest,
platform, architecture, canonical GitHub release URL, `signed: false` and
`signature: null`. `--verify-release PATH` re-hashes the archive, checks the
sidecar checksum, opens the archive's internal `manifest.json`, and rejects any
unsigned release manifest that claims a signature. The archive `manifest.json`
now lists `install_aids` and `signed: false`. `test-package-native.py` covers all
three archive layouts, executable script modes, tamper rejection, and actually
runs Linux install/reinstall/refusal/uninstall in an isolated temporary home;
Windows/macOS scripts are inspected but not runtime-tested here.

## Native updater core

`app/src/updater.rs` ports the Source updater contract from `desktop/update.js`:
GitHub releases API parsing, semantic version ordering, draft/invalid/untrusted
asset filtering, platform file selection (`-Setup.exe`, `-mac.dmg`,
`-linux.tar.gz`), exact Source view phases (`none`, `down`, `ready`, `after`,
`going`), atomic `.part` staging with cleanup and reuse of an already matching
file, progress callbacks, SHA-256 verification before installation, deferred
install while agents are busy, Linux release-page browsing, Windows
`--updated --force-run` launch and macOS disk-image open. Downloads are bounded
(1 GiB payload, 2 MiB manifest) and reject symlinked update directories or
non-regular files. Source has no signing key or detached signature metadata; it
verifies only the GitHub-published `sha256:` asset digest. Native follows that
contract and refuses assets/releases carrying unverifiable signature metadata
rather than treating it as trusted. There is no automatic install: `prepare_install`
re-verifies the staged SHA-256 and `complete_install` requires an explicit host
action; a user click initiates installation.

`tests/updater.rs` uses only an in-memory transport (no network) to cover Source
release filtering, view JSON, manifests, staging progress/reuse, tamper and
bound rejection, cancellation cleanup, busy-agent deferral, Windows/macOS/Linux
install actions and failure cleanup. The About settings tab exposes a localized
`Check for updates` action (using existing `update.*` strings where present),
shows check/download/ready/error states, and asks for explicit install/update
confirmation. Remaining limits: the native archive names (`Scoria-GPUI-*`) are
not yet the Source release names selected by `pick_release`, so published
Electron release assets are not auto-installed by this development build; a
future native release channel needs matching signed/distributable assets. No
code signing, notarization, update install on real Windows/macOS hosts, or real
GitHub network round trip is claimed by the tests. `about.rs` remains diagnostic
facts only.
