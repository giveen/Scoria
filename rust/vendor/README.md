# Public GPUI resize-constraints prototype

This reviewed public patch is enabled through the application's exact Cargo path patches. Both
directories retain the complete published crates.io 0.3.0 package contents and
Apache-2.0 licenses. They were extracted from public crate archives in the local
Cargo cache, not copied from a private checkout or mutable extracted registry.
Archive checksums match the application's registry lock before path activation:

| Crate | Public archive SHA256 |
| --- | --- |
| gpui 0.3.0 | `92c8921628e3982138048a3f759d156040a440ca299c99977a8472e4c311035c` |
| gpui_platform_linux 0.3.0 | `661f1ddbc3dd778f083f4bdffc931dfc13ad02c6d4c1b6b434c4b85dbcf12f51` |

The exact public download URLs, unchanged license hashes and changed-file list are
in [gpui-provenance.json](gpui-provenance.json). The small maintained delta is in
[patches/gpui-resize-constraints.patch](patches/gpui-resize-constraints.patch).
Cargo manifests/locks and all other published files retain their archive bytes.
Do not rewrite upstream files with a whole-tree formatter.
The repository's `.gitattributes` disables Git text conversion for this entire
directory so Windows checkout preserves the reviewed archive, notice and patch
bytes. Packaging continues to reject changed bytes; it does not normalize hashes.

The public `Window::set_resize_constraints(minimum, maximum)` accepts logical
client sizes. `WindowResizeConstraints::new` rejects nonfinite, negative,
overflowing or inverted dimensions before forwarding; minimum dimensions round
up and maxima round down. `None` or zero removes an axis constraint. A positive
maximum smaller than one logical pixel is rejected rather than silently converted
to the native unbounded-zero sentinel. Required backend renderer-capacity limits
remain when an application maximum is removed, preserving GPUI's creation-time
maximum-texture-size guard. Unsupported backends return an explicit
error so callers retain their existing fallback instead of caching false success.

Requested limits remain distinct from effective renderer limits. Scale, inset,
decoration and tiling changes are preflighted before geometry, hints or drawable
updates; impossible contexts retain the prior valid state with a diagnostic.
Refreshed hints commit with a valid redraw frame rather than an old buffer with
a newly queued buffer scale. Inset validation also precedes GPUI's frontend
assignment, with a default no-op hook preserving other backends and None behavior.
The filtered frontend transaction test verifies retention and skipped backend
application on rejection. Its scratch workspace supplies installed public font
compile fixtures for unrelated upstream tests; it makes no font-rendering claim.

The Wayland implementation uses its **owned typed** xdg_toplevel and wl_surface.
It caches validated logical **client/window geometry**, excluding CSD/shadow
extents. Normal/resizing configure sizes are constrained before those extents are
added; programmatic outer sizes remove extents, constrain the client, then add
them once. Fullscreen/maximized compositor geometry bypasses the limits and
returning to normal restores constrained saved geometry. With no API installation,
the published backend's path remains unchanged. Capacity validation converts the
renderer's physical limit through current device scale and subtracts decoration
extents. Popup/layer surfaces reject this toplevel operation. No raw wl_proxy
reconstruction, host socket inspection or private ABI access is used.

The prototype compiled through `/tmp/scoria-gpui-prototype/Cargo.toml` using only
scratch manifest/lock changes. A public-API test covers rounding, unbounded axes,
NaN/infinities, negative sizes, overflow, subpixel maxima and inverted bounds.
Three backend core tests cover retained scale/inset/tiling transitions, 18 combinations, fixed-card
grow/shrink/reset, unchanged unconstrained behavior, and invalid scale/inset or
renderer-capacity rejection. Selected gpui and Linux-library Clippy passes with
warnings denied. Application manifest/lock and packaging activation still require
the coordinated dependency review; this is not yet an integrated Scoria claim.

Run `LIBRARY_PATH=/tmp/scoria-native-libs python3 rust/scripts/verify-gpui-constraints.py --interactive --backend-tests --frontend-tests`
to recreate a scratch manifest with these two patches and run the public API test
plus the backend tests and interactive probe. The app manifest/lock are not written.
The actual-input reports in `tests/interactive-weston13/` and
`tests/interactive-weston16-hidpi/` pass 24/24 checks on the same executable:
`ab530b3be3c2c566221d888ff3383cdedc96d47da2fdc5bb11b1e54113faf974`.
Each performs 7 real bottom-right drags at 80/100/125/200% minima and fixed-card
380×540→480×620→380×540 transitions, maximize/fullscreen bypass and restore,
and graceful exit. They retain one toplevel throughout. Client measurements and
unaltered pixel frames match both scale 1 without CSD and scale 2 with 16 logical
pixels of CSD. No compositor was patched. Historical hints-only failures on
Weston 13/16 are retained in
`tests/wayland-hints-only-history.json` and the original13 frames under
`tests/history/`; they motivated actual client enforcement rather than accepting
protocol emission as success.

`bootstrap-owned-weston.py --version 13` or `--version 16` extracts checksum-pinned
public Ubuntu tooling under `/tmp`; no packages or maintainer scripts are installed.
Then use `smoke-gpui-wayland-resize.py --version 13 --scale 1 --inset 0` or
`--version 16 --scale 2 --inset 16`. The tests own Xvfb, a random mode0700 runtime
directory, Weston, their mouse/keyboard events and D-Bus session. System-bus
access fails closed. Rendering must report a software adapter; every owned process
has bounded cleanup. Full traces stay in the chosen temporary output.

The separate noninteractive `smoke-gpui-wayland.py` verifies exact typed min/max
protocol requests and rejection before effects under kiosk-shell. It complements
the actual interactive proof, which checks observed client geometry and pixels.
Run the verifier without `--interactive` to build that probe. Full application
Wayland regression, positioning/chrome, tray and Quick functionality remain
separate integration work; these fixtures do not establish the entire port.
