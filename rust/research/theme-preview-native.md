# Native Appearance theme previews

The four theme choices now show source-derived miniature sidebars, chat bodies,
the original ghost glyph, message bubbles, replies and composer. System combines
the Light and Dark previews along the original diagonal. The native radio group
uses the original four-choice arrow order and wrap behavior, preserves unrelated
preferences, and restores the selected theme on restart.

The renderer uses the existing GPUI SVG renderer and frame assets. Its four-slot
image cache includes width, scale factor, current bubble override and selection
colors. Bubble overrides follow the source CSS inheritance across all four
miniatures. Nested gradient IDs are namespaced to avoid collisions in System.
There is no new dependency, disk cache or background service.

Validation:

- Two Rust tests execute the unchanged original Appearance arrow handler and
  parse all three original CSS color tables: 35 key cases, plus 64 bounded SVG
  combinations with unique IDs and invalid-input checks.
- Fourteen physical native checks cover arrow wrap, Home/End behavior, unrelated
  preference preservation, restart without a command-line theme override,
  custom bubble persistence, the rendered Pine selection and no accidental chat
  creation. The visible-selection wait avoids capturing a pending repaint.
- The report pins binary
  `3ccebfb776d95b251c2f27b50c1a9b01ee05e43703ceeb532bd3fc4e42c7d1e2`.
- Three full native Appearance screenshots are paired with the original Electron
  captures in `visual/theme-preview-comparison/index.html`.

These checks use private software-rendered X11 windows. The screenshots still
show differences in fonts, settings scrollbars, swatches, picture controls,
sidebar and chrome. Source theme transitions, pressed animation, exact focus
visibility, hardware DPI, OS theme-change behavior, full-app Size scaling and
transparency remain separate work. This unit does not assert full Appearance
or platform parity.
