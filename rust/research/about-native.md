# Native About page

About now shows the package version/Beta badge, actual operating system/build and
architecture, native GPUI engine, data explanation, diagnostic copy and chats-home
opening. The four source release/source/report/sponsor destinations and translated
labels/hints are retained. License and rights text come from the existing locale
dictionaries. Cards support pointer and native keyboard activation; one Enter
press dispatches one action through GPUI's existing click handling.

Diagnostic copying reads the app-owned Basalt manager off the UI thread and
snapshots MCP connection counts. It omits server commands, names, credentials,
logs and conversation data. The clipboard text remains English, with the selected
language code. The copied label returns after the source's 1,600ms delay. Opening
the chats folder reuses `model::chats_home()` (including the isolated test override)
and GPUI's platform opener. It does not substitute a store/profile directory.

The core test runs 50 cases through the unchanged original `systemName` and
`AboutSettings.copyDetails`, covering Windows 10/11 build boundaries, macOS/Linux,
optional Basalt status and MCP counts/failures. The one necessary engine adaptation
is explicit: a GPUI app reports its real GPUI engine, rather than fictitious
Electron/Chromium versions. `sysinfo 0.31.4` and Windows-only `windows-version 0.1.7`
were already in the lockfile; direct references reuse their platform information.

The [physical report](../visual/native/about-smoke/report.json) passes 18 checks on
one pinned binary. It observes the real private clipboard by pasting into the
native settings input, checks the copied label, all four public link targets,
single Enter activation without conversation mutation, chats-folder creation and
inert disabled MCP records, and captures all three themes. All external openers
are owned executable shims, so no real browser/network or desktop file manager is
launched. [Three original/native pairs](../visual/about-comparison/index.html)
show the complete About screens.

The exact staged checkout passes formatting, all-target Clippy, the original-source
test and a Windows GNU all-target compile. Windows/macOS GUI opening/clipboard
behavior remains unverified. The source reference is an unbundled Electron fixture
showing version `0.0`; the native app correctly uses its package version `1.6.2`.
Frame spacing, font rendering, icons, focus-shadow details and hover animation still
differ. These screenshots do not establish complete settings or visual parity.
