# Profile ownership and activation

The original desktop requests Electron's single-instance lock before startup and
routes `second-instance` and macOS `activate` to `showMain`
(`desktop/main.js:449–512`). Native startup now acquires an OS file lock before
opening GPUI or loading the profile. A second launcher sends a bounded,
token-authenticated activation request to the profile's loopback endpoint and
exits after acknowledgement. It never opens another profile writer.

The owner queues activation until the root controller exists. X11 activation
maps the existing window, updates its hidden state, raises it and asks GPUI to
focus it. Other backends use GPUI activation. The macOS reopen callback uses
the same route. Explicitly different native profiles remain independent.

The lock inode is never unlinked. OS ownership releases on normal exit or crash,
so stale endpoint metadata does not determine ownership. Startup holds the lock
while replacing the endpoint. Endpoint files are private on Unix, use a fresh
random token, accept no commands beyond activation and contain no profile
contents. Bounded reads/deadlines reject invalid or stalled clients; shutdown
wakes and joins the listener before releasing ownership. Unix lock symlinks
are rejected. A busy but unresponsive owner produces a startup error after a
bounded wait instead of opening a second writer.

Evidence: `tests/instance.rs` has four substantive process/lifecycle/security
tests plus its child fixture entry. These exercise an actual separate owner
process, activation, clean exit, forced crash, stale endpoint replacement,
different profiles, untrusted/stalled clients and a Unix symlink refusal.
`visual/native/instance-smoke/report.json` records seven physical checks against
the pinned real native binary on a private X11 display, including a hidden
Quick-enabled root and preserved draft. All-target Clippy passed.

This coordinates native Scoria instances only. Electron/native cross-process
profile migration, actual Windows/macOS activation/minimized-window behavior,
Wayland compositor focus policy and OS application registration remain open.
