# Concrete remaining visual differences

These observations compare real Electron PNGs under `rust/visual/baseline` with native frames under `rust/visual/current`. They describe the captured UI, not a claim of behavior parity. Functional notes/calendar/protected-chat evidence is recorded separately in this directory.

1. **Notes panel layout and controls:** Electron opens an anchored panel at approximately x300,y12,w560,h197 in the empty state. Native opens a centered x340,y342,w600,h156 modal and dims the whole workspace. The reference has list/grid controls, a compose icon and its explanatory empty-state sentence; the native capture has a centered “+ New note” action and omits those controls/text. Core native note edits, pin, done and confirmed delete pass physical tests, but the screen differs substantially.
2. **Appearance features and previews:** Electron's theme previews depict a miniature workspace, selection checkmark and split light/dark System preview. Native's previews are simple nested rectangles. Native now includes a working “Chat picture” chooser between the background palette and Chat width, with separate comparison evidence below; its tiles and remove controls still differ. The first native message swatch appears orange while the reference default swatch is white. Check the mapping of the Default swatch separately from the theme's effective message color.
3. **Message rendering:** The refreshed native conversation now has the original seeded pink heading tone, language row, syntax colors and working code copy. Its heading pill is narrower, paragraph/list weight remains lighter, copy actions are text instead of the original glyphs, and download/fork actions are absent. The reference sidebar chat row has a second date line while native has one line. These remain visible in the “Planning a native workspace” fixture.
4. **Calendar affordances:** The reference has a pink calendar icon, an active Day segment, rounded navigation controls and a greeting pill above the empty state. The inspected native frame omits the icon/greeting pill, has plain glyph controls, and does not make the selected mode as clear. The native date strip is lower than the reference. Physical calendar CRUD/import is tested independently; those tests do not establish visual equivalence.
5. **Navigation and scroll affordances:** Main/sidebar controls still use small text glyphs in several places where Electron has SVG icons and capsule backgrounds. The original settings page has an explicit thin scrollbar; the native page scrolls but the inspected PNG does not show that reference indicator.

Prioritize Notes toolbar/layout and Appearance previews before small antialiasing or shadow differences. A later native build adds the missing Appearance picture control, documented below.

## 2026-12-16 refresh

The current matrix captures all 68 reference routes from one pinned native binary,
recorded in `../../current/capture-report.json`. The comparison gallery has no missing
capture routes. This is screen coverage, not approval of parity.

- General settings keep the reference's overall 780×640 geometry and tab order, but
  the native language control lacks its filled capsule, the close glyph is smaller,
  controls/sections sit several pixels higher, and the reference scrollbar is absent.
- Economy works through a native selection panel and manual summary action. The
  reference uses an animated arc; its interaction, visual layout and savings display
  have not been reproduced.
- Routines have a native editor/list and real agent dispatch. The reference's model
  chooser, cards, clock artwork and localized scheduling controls remain different.
- Basalt toolbar/sidebar controls continue to use text and Unicode symbols where
  the reference uses SVGs, pills, translucency and state animations.

Earlier pinned binaries passed nine physical routine checks, ten Economy checks,
and four split checks. Newer context/protection reports record their own SHA-256;
these runs should not be treated as one binary's complete regression coverage.
The previous pushed checkpoint passed 177 Rust tests after the context/protection/picture/awake/notification additions, browser handshake regressions, in-loop compaction, rich-note documents and tray protocol; formatting
and Clippy pass. Those checks do not validate remaining account adapters, system
services, interactive widgets, packaging or full visual parity.

The additional populated General files comparison is in
`../../context-comparison/index.html` (three pairs). Native rows now have image
thumbnails and source-compatible token estimates. Remaining differences include
row heights, bold names, document artwork, the dashed drop area and scrollbar.
The PNG file sizes differ because Electron canvas and Pillow encode the same
96×64 orange fixture differently. Original quick chat has an operational switch;
the native system integration is still pending.

The four password pairs in `../../password-comparison/index.html` show matching
two-stage creation and immediate-lock behavior. Card positioning, artwork,
typography, animations and timed removal confirmation still need parity work.

Chat pictures now have a separate five-state Electron reference and native comparison at
`../../backdrop-comparison/index.html`. The native background uses the source's 70% dark
and 62% light veil. The control's None/Add buttons and remove placement still differ;
original tiles have an overlaid cross, and source transitions and arrow-key focus behavior
are not yet reproduced. Native WebP is lossless, so payload sizes and decoded edge pixels
can differ from Electron's lossy canvas output. Per-theme selections use a native JSON
store instead of Electron localStorage; automatic migration remains open.

Linux awake settings have three additional original/native pairs in
`../../awake-comparison/index.html`, with functional evidence in `../awake-smoke/report.json`.
The native controls preserve the source's two switches and Linux lid hint. Section spacing,
switch dimensions, disabled-lid styling and surrounding Quick chat/Web controls still differ.
The physical workflow verifies the private logind protocol and descriptor lifetime; it does
not demonstrate real suspend/lid behavior on desktop environments or laptops.

Notifications have three additional setting-state pairs in
`../../notification-comparison/index.html`. Native delivery, sound policy, action routing
and badge counts have thirteen physical checks using a private desktop server and sound
process fixture. The preview remains a static card without the reference taskbar/count
animation, and disabled controls are not styled like Electron's. Native icon lookup and the
launcher protocol still need validation with installed desktop entries and real docks.

The completed tool-turn comparison in `../../agent-compaction-comparison/index.html`
uses the actual Electron renderer with a stored transcript fixture and a native turn
executed against a loopback provider. Native now uses the centered stacked-line summary
mark and localized count/folded wording. Message weights, copy affordances, sidebar dates
and surrounding spacing still differ. Nine physical checks and five focused Rust tests
verify successful, repeated, failed and cancelled compactions, preservation of original
tool results and continued requests. This does not establish full agent harness parity.

Notes now have a separate three-state comparison at `../../notes-comparison/index.html`.
The native shelf anchors beside its button, has the original 560px maximum width and
197px empty-state height, includes the explanatory sentence and original toolbar SVGs,
and supports persisted list/gallery modes with pinned notes first and newer notes next.
The older 68-screen matrix still shows the centered modal described in item 1 above.
Native page previews are plain text; rich formatting, date labels, badges, glass treatment,
focus restoration, transitions and the editor's format/checklist controls still differ.
The note CRUD and original-WebCrypto protected-note workflows were rerun against the new
panel in an isolated profile; the report is `../notes-smoke/state-regression.json`.
Additional physical checks verify automatic editor focus, working Escape after returning
to the shelf, blank-note cleanup on Back/Escape/outside click, and expiration/rearming of
the source's three-second deletion confirmation. Returning to the shelf focuses the root;
the source's exact compose-button focus restoration remains open.

The notification comparison has been refreshed after replacing the static preview with
the native desktop/toast/taskbar scene. The toast follows the source's 4.2-second rounds,
keyframe intervals and motion curve; the visible badge cycles 1 → 2 → 3 and pops in place.
Off rests the scene and disables Sound/Listen interactions. Three physical checks record
the badge frames and inert controls in `../notification-preview-smoke/report.json`.
The scene begins several pixels below Electron's, and its glass blur, gradient geometry,
off-state saturation, speaker wave animation and accessibility preference integration
still differ. Earlier observations of a static preview apply to the older pinned binary.

Three rich-note pairs are recorded at `../../notes-rich-comparison/index.html`. Native
pages now render titles, headings, inline styles/tones, preformatted text, quotes and
interactive checklists; gallery pages retain their formatting. Original DOM differential
tests and thirteen physical checks cover preservation, checkbox edits and encrypted saves.
The source editor is directly editable and has a top formatting toolbar and date; native
still opens a formatted page with an explicit plain-text editing fallback. Glass, typography,
date/badge placement, selection, toolbar and transition differences remain visible.

The native rich input now supports selection formatting and paragraph styles with
undo/redo, Unicode/grapheme editing and original-compatible encrypted saves. Twenty-one
physical checks and four direct GPUI handler/IME/geometry tests accompany
`../../note-editor-comparison/index.html`. Its explicit Format mode and toolbar still
differ from the directly editable original; date, paste conversion and exact styling
remain open. Those checks include plain-input/agent/notes regression reports with their
own recorded hashes.

The Quick comparison at `../../quick-comparison/index.html` records actual original
and native empty/completed/Renew windows. The native peer has functional provider,
file-drop, busy New and idle Expand behavior, but header controls, empty-state artwork,
composer placement, typography, geometry and animation still differ substantially.
