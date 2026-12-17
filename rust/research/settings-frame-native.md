# Shared settings frame and keyboard focus

The shared frame follows `media-settings.css:2533–2568` and the later glass
override in `overlays.css:2231–2244`, rather than treating the earlier opaque
settings rule as the final CSS. The page retains the Source inset/outer contour;
the shell uses its thinner glass rim and drop shadow. Default theme fallback
shades were measured on the original frames. The backdrop tint, selected row,
17px navigation glyphs, and 32px close button with its original 22px SVG geometry
now follow the Source themes and layout.

Live backdrop sampling/blur/saturation remains unimplemented. The native shell
uses an explicitly documented opaque fallback; its default-theme resemblance
does not establish glass parity over arbitrary content or custom appearance.

The real interaction test exposed a functional gap: Tab from settings could
reach the background Search button and Enter would open Search over the dialog.
The modal now contains forward/reverse keyboard focus. Its selected tab is the
single navigation tab stop, and Up/Down move through the sections like the
original `settings.js:439–458`. The close control has a translated accessible
name, visible keyboard focus, and Enter/Space activation.

The isolated binary
`f91938e2279484310d0304ae8126bd5e3ad4ad9fe45065b9284da76315bd429a`
passed eleven physical checks: initial paint, roving tabs, reverse-Tab wrap,
mouse close, shortcut reopen, Tab/Enter close, Escape and owned shutdown.
Thirty-six unaltered settings pairs cover all ten sections in Basalt/Dark/Light
plus the lower General and Appearance sections. Their dimensions and hashes,
capture report identities and exact binary identity are in
`visual/settings-frame-comparison/manifest.json`; the adjacent HTML is the
side-by-side gallery. These are Linux software-rendered X11 windows.

Page-specific controls/spacing, scrollbar and edge fades, responsive narrow/short
layout, live glass, spring navigation and panel/close-button motion still need
their own implementation and validation. The captures do not attest those gaps
or real Windows/macOS rendering as complete.
