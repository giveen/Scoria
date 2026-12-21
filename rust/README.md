# Scoria GPUI migration

The native port is being developed on `codex/gpui-port`. It is **incomplete**;
Electron remains the default application while native behavior and appearance are verified.
[The inventory](research/feature-inventory.md) records the remaining scope.

## Run

Install Rust 1.100.1 and the Linux GPUI build dependencies listed in
[the workflow](../.github/workflows/gpui.yml). PDF, Office, and media readers use
`poppler-utils`, `unzip`, and `ffmpeg`. The browser uses an installed Chrome or Chromium
with its standard sandbox and a separate Scoria-owned profile.

```sh
rustup toolchain install 1.100.1 --profile minimal --component rustfmt,clippy
npm run start:gpui -- -- --profile /tmp/scoria-native-review
npm run test:gpui
```

Use a separate profile while reviewing. Native preferences and secrets do not yet migrate
automatically from Electron. Credentials use the system keyring, and unsupported sign-in
adapters return an explicit error. Existing protected conversation/notes formats are supported;
password creation/removal reseals the original side stores and OGPS1 picture files.
Protected hidden/busy split-pane lifetimes and the complete media UI still need review.

The Linux wrapper supplies a temporary linker alias when the xkbcommon-X11 runtime is
installed without its development symlink. It does not change system libraries or the
global Rust toolchain. Windows/macOS CI builds have passed on earlier checkpoints;
native runtime behavior and packaging still need platform verification.

Native review archives can be built with `python3 rust/scripts/package-native.py --binary
rust/app/target/release/scoria` after a release build. Windows uses `scoria.exe`.
The archives include dependency notices, launch metadata and checksums; the macOS ZIP
contains an app bundle. [Packaging details and isolated Linux launch evidence](research/native-packaging.md)
record the remaining installer, signing and runtime gaps.

## Parity checklist and release gate

[The parity checklist](parity-checklist.md) gives every `MAP.md` unit one row with six
gates: implementation, tests, persistence, visual pairs, localization and platform
checks. A feature unit can close only when every gate is checked or marked not applicable
and its evidence paths exist.

`release-gate.py` is the single-binary release gate. It validates the checklist against
`MAP.md` (unit names and states), builds one pinned binary, runs preflight checks and
smoke scripts, records each report's binary hash and rejects binary drift, missing
reports or changed report hashes. A full manifest passes only when every automatic smoke
script passed on the pinned binary with a recorded report and the checklist has no open
feature unit. Two manual suites are excluded from the automatic run and stay run
separately: `smoke-native-package.py` needs a release archive from `package-native.py`,
and `smoke-native-wayland-size.py` needs a nested Wayland compositor and `--output`.
Alternate binaries work only for scripts that read their binary environment variable;
use the default debug binary for the full suite.

```sh
python3 rust/scripts/test_release_gate.py
python3 rust/scripts/release-gate.py check
python3 rust/scripts/release-gate.py run
python3 rust/scripts/release-gate.py verify
```

For a development slice, pass `--only <script-substring> --skip-preflight
--allow-incomplete` to `run`; that manifest is marked partial and cannot pass `verify`
as a release.

## Verify

```sh
rust/scripts/native.sh test
rust/scripts/native.sh clippy --all-targets -- -D warnings
cargo +1.100.1 fmt --manifest-path rust/app/Cargo.toml -- --check
python3 rust/scripts/smoke-native.py
python3 rust/scripts/smoke-native-split.py
python3 rust/scripts/smoke-native-browser.py
python3 rust/scripts/smoke-native-controls.py
python3 rust/scripts/smoke-native-state.py
python3 rust/scripts/smoke-native-notes.py
python3 rust/scripts/smoke-native-notes-rich.py
python3 rust/scripts/smoke-native-note-editor.py
python3 rust/scripts/smoke-native-skills.py
python3 rust/scripts/smoke-native-attachments.py
python3 rust/scripts/smoke-native-routines.py
python3 rust/scripts/smoke-native-economy.py
python3 rust/scripts/smoke-native-agent-compaction.py
python3 rust/scripts/smoke-native-passwords.py
python3 rust/scripts/smoke-native-context.py
python3 rust/scripts/smoke-native-backdrops.py
python3 rust/scripts/smoke-native-theme-preview.py
python3 rust/scripts/smoke-native-look.py
python3 rust/scripts/smoke-native-picture-controls.py
python3 rust/scripts/smoke-native-provider-cards.py
python3 rust/scripts/smoke-native-served.py
python3 rust/scripts/smoke-native-model-fallback.py
python3 rust/scripts/smoke-native-mcp-cards.py
python3 rust/scripts/compare-mcp-cards.py
cargo +1.100.1 build --manifest-path rust/app/Cargo.toml --example inhibit-fixture
python3 rust/scripts/smoke-native-awake.py
cargo +1.100.1 build --manifest-path rust/app/Cargo.toml --example notification-fixture
python3 rust/scripts/smoke-native-notifications.py
python3 rust/scripts/smoke-native-notification-preview.py
rust/scripts/native.sh build --example tray-fixture --example x11-close-request --example notification-fixture
python3 rust/scripts/smoke-native-tray.py
python3 rust/scripts/smoke-native-quick.py
python3 rust/scripts/smoke-native-copilot.py
python3 rust/scripts/capture-native.py --software --baseline-matrix --interactions --instruction-point 650,540 --output rust/visual/current
python3 rust/visual/compare.py --native rust/visual/current --output rust/visual/comparison
python3 rust/visual/compare.py --baseline rust/visual/context-baseline --native rust/visual/native/context-smoke --pairs rust/visual/context-pairs.json --output rust/visual/context-comparison
python3 rust/visual/compare.py --baseline rust/visual/password-baseline --native rust/visual/native/passwords-smoke --pairs rust/visual/password-pairs.json --output rust/visual/password-comparison
python3 rust/visual/compare.py --baseline rust/visual/backdrop-baseline --native rust/visual/native/backdrops-smoke --pairs rust/visual/backdrop-pairs.json --output rust/visual/backdrop-comparison
python3 rust/visual/compare.py --baseline rust/visual/awake-baseline --native rust/visual/native/awake-smoke --pairs rust/visual/awake-pairs.json --output rust/visual/awake-comparison
python3 rust/visual/compare.py --baseline rust/visual/notification-baseline --native rust/visual/native/notifications-smoke --pairs rust/visual/notification-pairs.json --output rust/visual/notification-comparison
python3 rust/visual/compare.py --baseline rust/visual/agent-compaction-baseline --native rust/visual/native/agent-compaction-smoke --pairs rust/visual/agent-compaction-pairs.json --output rust/visual/agent-compaction-comparison
python3 rust/visual/compare.py --baseline rust/visual/notes-baseline --native rust/visual/native/notes-smoke --pairs rust/visual/notes-pairs.json --output rust/visual/notes-comparison
python3 rust/visual/compare.py --baseline rust/visual/notes-rich-baseline --native rust/visual/native/notes-rich-smoke --pairs rust/visual/notes-rich-pairs.json --output rust/visual/notes-rich-comparison
python3 rust/visual/compare.py --baseline rust/visual/note-editor-baseline --native rust/visual/native/note-editor-smoke --pairs rust/visual/note-editor-pairs.json --output rust/visual/note-editor-comparison
python3 rust/visual/compare.py --baseline rust/visual/quick-baseline --native rust/visual/native/quick-smoke --pairs rust/visual/quick-pairs.json --output rust/visual/quick-comparison
```

UI checks require Xvfb, xdotool, ImageMagick, Pillow, and Tesseract. They create isolated
profiles and use Mesa software rendering and loopback fixture servers. They do not contact
real model services or launch the user's inference engine. Each capture report records its
binary hash; evidence from different hashes is not interchangeable.

## Evidence and limits

- [Electron reference](visual/baseline/report.json): 68 real window captures, settings schema,
  and all seven locale dictionaries.
- [Comparison gallery](visual/comparison/index.html): matched screenshots and explicit missing
  routes. A matching filename or low pixel difference is not a functional parity pass.
- [Current 68-screen review](visual/current-port-comparison/index.html) refreshes every
  original matrix view; [review findings](visual/current-port-review/visual-review.md)
  identify remaining controls/layout gaps and two corrected capture routes. Reports
  retain their separate binary hashes.
- [State checks](visual/native/state-smoke/state-smoke-report.json): physical calendar,
  notes and password-protected conversation workflows, plus a compatibility regression for
  recurrence details, exclusions and custom zones on title edits.
- [Notes shelf checks](visual/native/notes-smoke/report.json): original empty explanation,
  gallery/card navigation, pinned/newest list ordering, view persistence, narrow windows,
  automatic editor focus, removal of blank notes on leaving and three-second delete guards.
  The native layout choice uses `notesLayout` in native preferences; Electron's localStorage
  preference is not automatically migrated. Rich editing, dates, glass and animations remain open.
- [Rich note checks](visual/native/notes-rich-smoke/report.json): native styled pages and
  gallery previews, checklist edits/restart, format preservation and protected saves readable
  by original WebCrypto. Four Rust tests include fourteen cases executing original DOM helpers.
  Native selection editing is validated separately below; source toolbar/layout and paste
  conversion still need parity work. The explicit plain editor removes formatting on the
  first actual text change. [Implementation details](research/notes-rich.md).
- [Rich editing checks](visual/native/note-editor-smoke/report.json): selection formatting,
  paragraph styles, Unicode paste/grapheme editing, undo/redo, restart and protected saves.
  Four direct GPUI handler tests exercise IME/UTF-16/history/geometry; seven model tests
  include eight actual original-browser formatting cases. The source toolbar, date,
  paste conversion and exact rendering remain open.
- [Split checks](visual/native/split-smoke/report.json): concurrent turns, separate histories,
  retained hidden panes, per-chat settings and existing-pane focus.
- [Browser checks](visual/native/browser-smoke/report.json): native address entry and page
  typing/clicks reaching real Chrome DOM.
- [Routine checks](visual/native/routines-smoke/report.json): physical schedule creation,
  pause/manual/due runs, durable outcomes, retained chat history and visible drafts.
- [Economy checks](visual/native/economy-smoke/report.json): original-format settings,
  non-destructive manual compaction, resumed context, and failure preservation.
- [In-loop compaction checks](visual/native/agent-compaction-smoke/report.json): growing
  tool results trigger bounded summaries, resume within the same turn, retain the original
  transcript and count summary usage; failed summaries preserve completed checkpoints
  and stop further calls. The paired Electron screenshot renders a stored fixture.
- [Password checks](visual/native/passwords-smoke/report.json): two-stage password creation,
  immediate lock, original WebCrypto compatibility, restart and removal with media resealing.
- [Global context checks](visual/native/context-smoke/report.json): real Settings picker/drop,
  cached text/image request delivery, restart without original files, and removal.
- [Chat picture checks](visual/native/backdrops-smoke/report.json): real Appearance picker,
  visible background, restart, theme isolation, keyboard selection and removal.
- [Theme previews](visual/theme-preview-comparison/index.html),
  [color swatches](visual/look-comparison/index.html), and
  [picture controls](visual/picture-controls-comparison/index.html) have refreshed
  Electron/native pairs. Separate physical checks cover radio arrows, visible
  selections, restart, matching-color ordering, private file picking and corner
  removal. The original code supplies 35 theme-key, 746 Look and 1,456 picture-key
  differential cases. Full-app Size, transitions, focus-visible details, fonts,
  row spacing and cross-window preference updates remain open.
- [Provider cards](visual/provider-cards-comparison/index.html): five API/local/custom
  cards have seven source/native pairs and 59 physical checks for credentials,
  latest-request discovery, manual models and context limits.
  [Served inference](research/served-inference.md) covers native Ollama,
  LM Studio/llama.cpp/custom transports, cancellation, capability retries and
  refusal refresh, with 13 physical checks and actual-source request/HTTP oracles.
  These use owned fixtures; real services/accounts and remaining provider cards
  still need review. [Model fallback](visual/native/model-fallback-smoke/report.json)
  verifies unavailable canonical choices persist their effective replacement
  across two turns without changing global preferences.
- [Awake checks](visual/native/awake-smoke/report.json): real General settings switches,
  live/paused routines, per-setting descriptor replacement, restart and termination release,
  verified against a private D-Bus logind fixture.
- [Notification checks](visual/native/notifications-smoke/report.json): focused/background
  turns, native desktop action routing, launcher badge protocol, sound process/Listen,
  approval requests with denial, persisted preferences and restart on an isolated desktop bus.
- [Notification preview checks](visual/native/notification-preview-smoke/report.json):
  physical frames show unread badges 1, 2 and 3; disabling notifications rests the preview
  and makes Sound/Listen inert. Original desktop-colored artwork, toast timing and motion
  curve are rendered natively; exact glass, gradient geometry, speaker animation and
  desktop reduced-motion preference integration remain open.
- [Tray checks](visual/native/tray-smoke/report.json): real X11 close requests hide the
  same window when live/running routines need their owner; a pending reply completes while
  hidden and notifies through the private desktop fixture. Open restores the chat; host loss
  restores visibility; Quit exits. Three Rust tests check the native desktop tray protocol,
  original localized labels and lifecycle. [Platform limits](research/native-shell.md).
- [Quick checks](visual/native/quick-smoke/report.json): X11 global shortcut, actual
  provider turns/file drops, idle Expand, busy New with retained turns, notifications
  and Escape hide. Shortcut configuration uses the original quick.json; tests include
  original JavaScript normalization and real private-Xvfb conflict/release behavior.
- [Copilot checks](visual/native/copilot-smoke/report.json): official CLI account/model
  protocol through an owned fixture, native effect approval/denial, stopped streams and
  quitting with a pending reply. Nineteen focused tests cover original helper differences,
  retained tool sessions, cancellation/concurrency and summary isolation.
  [Runtime limits](research/copilot-native.md) include real accounts, quota display and
  the source's shared warm-process behavior, which still need validation or implementation.

Usage now reads the original daily/model ledger and records individual successful requests,
including tool steps and summaries. Its periods, daily bars and month navigation have
[source differentials and native GUI checks](research/usage-native.md). Native account
balance/allowance adapters and per-minute refresh have source, loopback and public-fixture
UI checks. Successful source-compatible responses also record rate headers atomically;
live accounts, usage peek and full visual parity remain open.

General settings use the original context store for standing instructions and cached text/image
files with thumbnails. These files are injected into requests without modifying saved conversation messages.
Unsupported media, externally selected file tool permissions and full previews remain open.

Appearance supports importing up to twelve chat pictures, centered thumbnails, independent
light/dark selections, restart persistence and removal. Picture payloads and the index use the
original JSON shape; native per-theme selections live in `backdrops/picks.json` because Electron
keeps those picks in localStorage. Native WebP output is lossless; Electron uses lossy quality
settings. Orientation/animation, tile layout and complete keyboard parity remain open.

On Linux, enabled future routines acquire a logind sleep/idle inhibitor, optionally including
the lid switch. Pausing the last live routine, disabling the setting or quitting closes the
descriptor. Configuration uses Electron's profile-level `awake.json`. Authorization errors are
visible in General settings. Windows uses a detached restoration watchdog; macOS uses
caffeinate and the original administrator-authorized lid watchdog. Both have original
script differential and owned-process tests. Actual platform power/lid behavior remains
unverified. [Windows details and recovery difference](research/windows-awake.md) and
[macOS evidence](research/macos-awake.md).
Capture harnesses isolate the system bus to avoid host power effects.

Linux notifications use the desktop notification server, with separate sound playback through
`ffplay` and the original bundled MP3. The profile-level `notify.json` matches Electron's format.
Focused chat replies stay quiet; background completions and approval requests can notify and
open the originating chat. Unread counts use the launcher badge protocol. Real desktop/dock
and audio hardware, Windows/macOS delivery, mini/quick chats and complete preview parity remain
open. Capture harnesses isolate both D-Bus addresses and use dummy audio or a sound-process fixture.

On X11, a registered desktop tray host lets the root window stay alive but hidden while
live/running routines need it. A missing/lost tray host preserves or restores an accessible
window. Wayland retains ordinary close behavior until native per-window hide/show is
available. X11 Quick now has its own working composer and global shortcut, shares service
handles and transfers idle chats after checked persistence; busy New retains the old turn.
Quick geometry/freshness and shortcut recording have isolated physical checks. Its photo
popup now supports navigation, protected pictures and owner-scoped cleanup. The main
window uses a live in-page viewer with source sizing and explicit consent before loading
untrusted Markdown image origins. Blur/transitions/card styling, calendar background
ownership and Wayland/Windows/macOS integration
remain open. This service retains the existing GPUI owner; Electron
reconstructs its main renderer instead.

[Main photo checks and comparisons](research/main-photo.md) cover the in-page viewer
and protected/Quick ownership. [Imported attachment checks](research/imported-attachment-content.md)
cover cached Electron content without reopening old paths. Native agent requests also
load [bounded project instructions](research/project-guide.md) and expose
[MCP resources and prompts](research/mcp-agent-catalog.md); their remaining policy and
harness gaps are recorded separately.

[Workspace modes and drafts](research/workspace-modes.md) cover separate Chat/Scoria
records, temporary/private chat behavior and ownership of unsent composer data.
[Native commands](research/commands.md) cover approved shell/Git execution, bounded
output, cancellation and owned process cleanup. [Permission modes](research/permissions.md)
compare 1,818 decisions with the original classifier and physically exercise live
mode changes, stale cards and read-only Git. Saved Always Allow grants and the
original approval-card presentation remain a separate implementation task.

[OpenCode protocol and settings evidence](research/opencode-native.md) covers the four
request routes, catalogue selection and debounced key verification. The
[shared model picker](research/model-picker-native.md) resolves the source catalogue,
supports grouped keyboard navigation and confirms/compacts before a model switch
with history, with 23 physical checks. Drum/blur/placement and multi-model slots
still need work. [Chat forks](research/chat-fork.md) preserve cached attachments,
protected media and durable pending questions, with 38 physical checks;
branch/sidebar presentation remains a separate task.
[MCP configuration forms](research/mcp-settings.md) include 15 physical checks,
41 original-parser cases and three original/native form comparisons; OAuth and remote
authentication remain open. [MCP server cards](research/mcp-cards-native.md) add source
captions, tool annotations/switches, server switches, catalogue tabs/preview and explicit
six-source discovery with 21 physical checks, three settings tests and eight paired frames;
generic form visual parity and switch motion remain open.

[Helper agents](research/helpers-native.md) provide the owned state, runtime and Desk
foundation, agent-loop registration and execution, a per-chat real provider-agent runner,
`store/helpers/<chat>.json` persistence, a top-center helper island with stop/tell
controls, automatic helper-report notes, main-agent wake after helpers finish, and
lock/delete helper cleanup. Focused Rust tests and physical loopback checks cover spawn,
stop, restore, report injection, wake and persistence; helper approval/Rules parity, Desk
tool integration and full UI/visual parity remain open.
[Markdown photo promotion](research/photo-markdown.md) records 40 original-renderer
comparisons and the remaining transcript/media differences.

Native skills support discovery, reviewed installation and agent resource tools. Routines
support persisted schedules and native agent dispatch; their UI and system integration
still need parity work. ChatGPT sign-in uses PKCE and the system keyring; it has been
tested against isolated OAuth fixtures, not a real account.

[Remote web access](research/web-access-native.md) serves the original browser frontend over the Source-compatible LAN HTTP/WebSocket protocol with packaged assets, Origin/Host checks, uploads and native store/quick/notify/awake/routines/calendar/skills handlers, with loopback tests and 21 physical checks; LLM/browser/MCP/auth/rules channels and a real browser session remain open.

Large gaps remain: interactive blocks, math/diagrams and media UI;
multi-model slots and the full agent harness; remaining account/CLI adapters; native system services,
quick chat and packaging; complete settings behavior; and exact layout/icon/animation parity.
See [the migration map](MAP.md) and [visual findings](visual/native/state-smoke/visual-review.md).
