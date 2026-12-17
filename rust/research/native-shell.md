# Native shell progress

The native Linux tray now exports both `org.kde.StatusNotifierItem` and
`org.freedesktop.StatusNotifierItem`, plus a `com.canonical.dbusmenu` menu. It supplies
the bundled icon as an 18px ARGB pixmap, source-matched labels for all seven locales,
Open and Quit actions, and watcher registration/host availability tracking. It
re-registers after a watcher restart. Quick chat stays hidden and disabled in the
menu until a real quick window owns its conversation.

The X11 main window's standard `WM_DELETE_WINDOW` request is intercepted only when
a live or running routine requires its owner and a usable desktop tray host is
registered. The same window is unmapped; its GPUI root, routine timers, input drafts
and pending model requests stay alive. Tray Open maps that window and requests
activation; Quit exits explicitly. A lost tray host maps a hidden window again,
and failed map requests remain pending for retry. With no live routine or no usable
tray host, normal close behavior is retained.

This is a partial shell port. Electron destroys its main renderer and reconstructs
it when needed; native retains its existing owner to support the current routine
implementation. Main-window busy-turn retention is verified, but does not establish
quick-window ownership/handoff parity. Source quick chat, global shortcut, startup,
geometry, blur/hide policy and photo window are still open. Calendar reminder
background ownership also remains open.

GPUI 0.3 Linux implements `App::hide` and `App::activate` as log-only no-ops. The
X11 bridge therefore uses the installed x11rb/raw-window-handle dependencies to
map/unmap the app's actual X11 window. GPUI handles its UnmapNotify/MapNotify events
and updates visibility. Wayland has no equivalent per-window hide API exposed here;
the native port currently preserves normal close behavior there. Windows/macOS
tray and close-to-tray implementations remain open.

Evidence:

- `app/tests/tray.rs`: real private-bus properties, menu signature, icon byte format,
  actions and disabled Quick policy; all original desktop label dictionaries;
  host absence, registration refusal, host changes, watcher restart and drop cleanup.
- `scripts/smoke-native-tray.py`: eight physical X11/private-desktop checks, including
  real WM_DELETE requests, delayed model completion while hidden, background desktop
  notification and unread badge, reopening the same conversation, tray host loss and
  hidden Quit. It uses Xvfb/lavapipe and a loopback model, and never touches host desktop
  or power services. Report and screenshots: `visual/native/tray-smoke/`.
- `app/examples/x11-close-request.rs` sends the standard close request. `xdotool
  windowclose` directly destroys an X window and bypasses a window-manager close veto,
  so it is unsuitable for testing this lifetime path.

Protocol references: [StatusNotifierItem](https://www.freedesktop.org/wiki/Specifications/StatusNotifierItem/StatusNotifierItem/)
and [StatusNotifierWatcher](https://www.freedesktop.org/wiki/Specifications/StatusNotifierItem/StatusNotifierWatcher/).

## Quick window checkpoint

The subsequent X11 Quick window now opens from a real owned global key grab and
the tray, using the source quick.json defaults and shortcut validation. A separate
QuickShell owns the selected Scoria peer and retains previous busy peers when New
is pressed. Providers/models, MCP clients, context, skills, routines, protected-state
guard, notification service and Basalt/browser managers use shared service handles;
each peer starts with empty notes, attachments and unlocked secrets. Quick exposes
its own composer/model/effort/file-drop controls and omits the embedded browser UI.

Main-window claims select/raise a busy Quick owner; an idle owner is flushed and
released before main reads its transcript. The merged index is reloaded after this
transfer. Expand preflights and flushes the main destination, then flushes/releases
the idle quick peer. A busy or read-only main destination currently keeps the chat
in Quick with an error; full background-main-conversation switching remains open.
Routine dispatch treats an existing quick turn as busy. Notification looking keys
come from the actual selected pane in each focused/visible window; a retired quick
turn can notify without being mistaken for the selected chat.

The shortcut recorder intercepts keys before GPUI app actions, so recording Ctrl+Q
does not quit the app. Escape and blur cancel; invalid plain letters keep recording.
Conflicts preserve the saved accelerator and its previous owned grab. Its waiting
thread polls the X11 connection and an owned shutdown socket without periodic wakeups.
Source 10-minute freshness preserves busy chats and unseen hidden replies; the
absence clock includes suspend. Source differential tests cover all freshness flags
and the exact timeout boundary, plus numeric-array coercion and negative monitors.

Source/validation remains partial: glass/animations, exact
layout and remaining keyboard/provider/account affordances still need parity work.
Only X11 has the native shortcut/window implementation. No platform or behavior has
been waived. The earlier statement that Quick is hidden in the tray describes the
previous checkpoint; it is now exposed while the real Quick feature is enabled.

`tests/quick_config.rs` compares validation, quick.json normalization and Linux
placement with actual original desktop/quick.js. `tests/quick_hotkey.rs` creates a
private Xvfb server and verifies real delivery, conflict refusal and release. Twelve
physical checks in `visual/native/quick-smoke/report.json` cover provider turns,
original quick markers, idle transfer, busy New/old-turn completion, physical file
drop and request delivery, visible-quiet and retired-turn notification policy, and
Escape hide. Three actual original Quick window captures (empty, a stored completed
fixture and actual Renew UI) are compared at `visual/quick-comparison/index.html`; they show substantial
remaining header, empty-state, composer positioning and typography differences.

Thirteen physical checks in `visual/native/quick-settings-smoke/report.json` cover
shortcut conflict refusal, release/replacement, pressed-key recording, Ctrl+Q,
Escape cancellation, modifier order, the actual quick window and persistent Off.
The original twelve Quick checks were rerun after recorder/freshness integration.

Quick permanent Delete now asks twice within three seconds, cancels/declines a busy
turn, waits for its owner to stop, and removes the source seven stores plus its
latest index entry and routine links in one recoverable operation. The scheduler
and store use their normal lock order, with no nested Store mutation. Failed final
cleanup restores opaque chat stores, index and quarantined picture tree; focused tests cover recovery,
concurrent index preservation, routine-lock completion and empty-folder release.
Only an empty app-owned workspace can be released; agent-created files remain.
Ten physical checks in `visual/native/quick-delete-smoke/report.json` include
confirmation expiry, all seven sidecars, real busy cancellation and a deliberately
late provider response that cannot recreate the deleted chat. Picture deletion
renames only the exact owned profile/pictures/<id> tree, rejects symlink roots,
and cleans the quarantine after commit. Other chats and descendant symlink targets
remain untouched. A post-commit cleanup failure retains the remaining quarantine
and surfaces a warning on the fresh owner rather than recreating the deleted chat.
Exact icon styling,
pointer-leave disarming and deletion animation remain open.

The X11 title and corner now move/resize the actual popup, including the source
minimum card size, title double-click home and corner double-click size reset about
the existing center. The controller uses the RandR monitor nearest the pointer and
intersects its bounds with the current EWMH work area. Releases persist normalized
center shares and logical dimensions to quick.json; showing a hidden card applies
that geometry on the pointer's display. Eleven private physical geometry checks
in `visual/native/quick-geometry-smoke/report.json` include drag, resize, reset,
minimum size, a changed work area, hide/reopen and process restart. Source math
differentials cover scale2 and negative monitors; mixed-DPI multi-monitor hardware
and per-monitor complex panel struts still need validation and parity work.

## Initial photo viewer checkpoint

Native image attachments now have real previews and a separate photo window with
source frame sizing, intrinsic image sizing, bounded previous/next/Home/End,
Escape, Close, filename and count. Existing user image blocks, original `images`
records, generated pictures and Markdown image addresses are recognized. Images
load on background workers with byte, pixel and animation limits; GIF, WebP and
APNG preserve frames. The original Bing sharper-image fallback is retained.

The owned `ogpic://chat/<id>/<name>` resolver validates the active chat, filename,
regular file and directory boundaries. It reuses the source-compatible OGPS1
picture key envelope. Decoded media stays in memory and uses scoped GPUI render
images rather than the global encoded-image asset cache. Leaving/locking/changing
protection cancels loaders, invalidates leases, evicts render images and closes the
viewer. X11 additionally hides a photo immediately if its owning pane is dropped.
Quick hide and main close dispose their photo children; a photo cannot open through
a settings/menu/approval overlay. Photo focus contributes the actual owner's chat
to notification looking keys.

Cross-window updates use the captured owner window and an atomic media lease.
Observing the Scoria owner with GPUI `observe_in` on a photo window associates that
owner with the wrong window and breaks later `update_in` routing; the implementation
does not do that. X11 native show also sets input focus explicitly: GPUI activation
only sends a window-manager message, insufficient for an override-redirect popup
or a private display without a window manager.

At that checkpoint, `tests/photo.rs` had six focused cases, including actual original quick-photo.js
frame/desktop placement differentials, active-owner authentication, malformed and
symlink paths, source/imported message formats, animated decoding limits and an
owned loopback web-image response. `visual/native/photo-smoke/report.json` records
26 physical private-desktop checks at that checkpoint covering the Quick image draft, real provider
image blocks, navigation, child lifetime, actual password UI, sealed picture load,
relock, main close and activation, and dropping an idle Quick owner during main
handoff while its photo is open. The viewer keeps a separate weak registry handle
so cleanup does not depend on upgrading a pane that has already disappeared.
The initial `visual/photo-comparison/index.html` paired four
actual original/native captures. The green original fixture characterizes the
original renderer; native OGPS1 loading is physically exercised separately.

The three photo frame captures closely match source dimensions and image placement;
the Quick attachment/composer layout still differs visibly. Shadows, transitions,
exact glyphs and platform presentation remain under review. Main initially used
the same native photo popup; the follow-up below replaces that main presentation.
X11 is the physically tested native positioning/focus/lifetime backend. Generic
GPUI photo construction compiles on Windows; its runtime, Wayland/macOS runtime,
non-X11 turn recentering and immediate owner-drop hiding remain required work.

## Main in-page photo follow-up

Main now presents the source-sized photo in the existing window, across split panes,
with live resizing, theme colors, source chevrons, the blue Close pill and a validated
source-link footer. Quick retains its actual popup. Unknown remote photo origins
require an explicit load decision using the original media-embed trusted-host rules;
permission covers only the selected URL and expires with its media scope.

`tests/photo.rs` now passes eight cases. The main physical test passes 19 checks,
including zero automatic requests to an owned loopback origin, explicit loading,
image sizes, resize, navigation, backdrop and opener focus. The Quick/protected test
passes 27 checks with actual in-page OGPS1 decryption, hide/restore and relock.
`visual/main-photo-comparison/index.html` pairs five actual original Main captures;
`visual/photo-comparison/index.html` now pairs three actual Quick captures. The green
protected-media comparison moved to the correct original Main presentation.

See [main-photo.md](main-photo.md) for ownership and remaining blur/animation/card
gaps. Linux all-target Clippy and Windows GNU all-target compilation pass; native
runtime checks beyond Linux remain outstanding.
