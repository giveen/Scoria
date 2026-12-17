# Whole-app Size

The owning source is `desktop/size.js` and `SizeSettings` in
`src/settings/settings-appearance.js`. Native Appearance has working Fit screen,
smaller/larger buttons and the resolved percentage. Ctrl/Cmd plus/minus chooses the
next discrete size; Ctrl/Cmd 0 restores Auto. Enter/Space activates focused controls.
The source-compatible profile `size.json` stores only `choice`: `"auto"` or
`[0.8,0.9,1,1.1,1.25,1.5,1.75,2,2.5,3]`. Missing/malformed/invalid saved choices
default to Auto without rewriting the file. Checked atomic persistence completes
before a new choice is applied; a failed save retains the old choice.

Auto measures the display's logical work area against 1920×1080, takes the smaller
axis ratio, clamps 1–2.5 and rounds to 0.05. Manual choices remain fixed across
displays. The app observes display changes and refreshes existing windows. Initial
window dimensions grow with zoom and cap at 92% of each work-area dimension. A main
window keeps minimum 500×zoom by 540×zoom, capped at 92% of work-area width/90% height.
Split doubles the already-capped single minimum width, again capped at 92%. Ordinary
undersized windows enlarge and clamp to the display; maximized/fullscreen windows
retain their bounds. These calculations match 2520 unchanged-source cases,
including half-step fit rounding, negative work-area origins and split bounds.

## Coordinate ownership

GPUI `set_rem_size` scales rem lengths but leaves literal Pixels unchanged.
`size_ui::design(value)` returns `rems(value/16)`; each window's rem size is
16×resolved zoom. Fixed design dimensions, text, padding, borders and radii use
design lengths. Custom drawing resolves design pixels against its owning window.
No GPUI fork or device-scale override is used. The read-only
`scripts/audit-size-lengths.py` inventories remaining pixel sites for review.

Measured pointer/caret/selection/IME positions, scroll offsets, raster dimensions
and native window bounds remain Pixels. Input font/line/inset/caret constants scale
before measurement. Virtual-list height estimates reset after zoom. Notes and
Appearance calculations use viewport divided by zoom. Markdown/rich-note underline
thickness includes zoom. Main Photo fits in page coordinates, then maps its
frame/image rectangles back to screen coordinates. Quick/photo placement separates
device scale from app zoom; native bounds divide by device scale exactly once.
Quick resize persists unscaled card dimensions and updates its non-resizable native
hints before requesting a new card size. Main-window size changes refit Quick
without replacing a chat owner or restarting a turn.

Sidebar docking/split eligibility compare page widths: the existing 970-point
two-pane requirement and 1000-point desktop minimum keep their source meaning.
Welcome starters wrap as `shell.css` specifies when zoom narrows the page. Privacy
guards, read-only peers, pending approvals and busy turns retain their entities.

## Native geometry and limits

X11 updates owned `WM_NORMAL_HINTS` and window bounds. Windows installs a subclass
on the owned HWND for `WM_GETMINMAXINFO`; frame insets are included, position uses
owned `SetWindowPos`, and storage releases at `WM_NCDESTROY`. Its runtime fixture
creates only an invisible message-only window and checks minima/cleanup. macOS
uses the owned NSView's NSWindow content minimum/size/origin, accounting for Cocoa's
bottom-up coordinates. Windows/macOS runtime interaction remains unverified
locally; Windows GNU all-target cross-compilation passed. CI must execute the
Windows message-only fixture.

GPUI 0.3.0 exposes no dynamic minimum-hint or position setter on Wayland. The fallback
corrects undersized client geometry with GPUI resize; placement remains compositor
controlled. This is not proof of source native resize prevention. A safe backend
API extension remains required for exact Wayland minimum-hint parity. The source
Windows titlebar-overlay 36×zoom presentation also remains a separate native
caption/chrome requirement; an OS caption is not claimed equivalent. Fixtures do
not change host desktop settings, shortcuts, D-Bus services or power configuration,
and use no real accounts or GPU/model services.

The source's rolling percentage/press transitions remain a motion-parity item;
steady-state SVG controls, keyboard focus rings and disabled boundaries are implemented.

## Evidence

Two core tests cover 2520 actual-source arithmetic/state cases and profile
persistence/failure behavior. A real GPUI TestWindow checks measured pointer,
UTF-16 selection and IME geometry at 80%,100%,125% and 200%.

`capture-electron.cjs --size-screens` captures five original frames under private
1920×1080 Xvfb: Auto 100%, manual 125%, manual 80%, actual Ctrl+=→90%, Ctrl 0→Auto.
The report in `visual/size-original/` records minima 500×540,625×675,400×432,
450×486 and 500×540 respectively.

Owned native software-X11 scripts cover real controls/keys/restart, native minimum
hints and undersize correction, Auto on 1280×720 and 3840×2160, image drops/viewer
hit targets/fit/navigation at four sizes, concurrent split turns surviving live
zoom, and Quick card/composer/custom resize/shared Fit. They use disposable
profiles, private displays and owned loopback peers. Reports and unaltered frames
live in `visual/native/size*-smoke*/`; each report identifies its pinned executable
hash. These results do not establish real desktop/Wayland/native Windows/macOS
interaction or full Electron-port completion.

The final seven native reports pass 78/78 checks on executable SHA256
`6264eba77d86ad603182a0a084ae5c4b85694283ea708ddb717cc26d2a374093`:
controls/restart 18, 4K Auto/work-area changes 5, 720p Auto 2, media 16, concurrent
split 12, Quick 15, and device-scale-2 Quick 10. Every report has `error:null`.
The measured-input test also changes zoom live in the same GPUI TestWindow before
checking selection/composition again. All-target Clippy and Windows GNU all-target
checking pass. The earlier full working-tree suite passed 458 tests; the selective
Size checkpoint must be validated separately because unrelated Copilot work was
present in that working tree.

The root-owned isolated Size checkpoint subsequently passed all 472 test
executions, all-target Clippy, formatting and Windows GNU all-target checking.
Its independently built executable
`ea32fdd60961bbed551c3c35e3ceb1a391f404a4d209ee726a19fda80ae8f131`
passed the 18 controls/restart/native-minimum GUI checks again. The report and
three captured control states are retained in `visual/native/size-checkpoint-smoke`.
The Windows workflow also runs the owned message-only-window fixture explicitly;
that workflow result is required before claiming Windows runtime validation.

`visual/size-comparison/index.html` pairs the unaltered original/native Auto, 125%
and 80% frames. At 125%, both render the 34-point round controls at 42.5 screen
pixels, retain the same text wrapping within the Size description and show 125%.
The native page scroll offset differs; surrounding Chat width/Activity controls
still have independent presentation differences. This comparison establishes the
Size control and scaling behavior, not a claim that all Appearance markup matches.
