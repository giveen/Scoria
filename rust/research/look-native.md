# Native Look color controls

The native message/background swatches use recorded original Look data, including
all colors, old-name aliases and matching-color pairs. Picking a background puts
its matching bubbles after Default; picking a bubble puts matching backgrounds
first. A separator follows the matching choices. Each row keeps its own order
while its selection changes, as in the original renderer.

Native controls now have source-sized pills/discs, a gap plus outer selection
ring, named radio groups, one selected tab stop, arrow-key wrap and focused target
selection. System-theme row captions name the resolved Light/Dark theme. The
Default swatch shows the source composer colors, independently of the existing
native Basalt message default.

Validation:

- One Rust differential test runs 746 cases against the actual original Look
  methods and LookSettings arrangement/key handler. It compares every color,
  legacy alias, selected ID, matching order, separator and key result.
- Fourteen isolated native UI checks exercise both rows, arrow wrap, Home/End,
  visible names, matching reorder, preference preservation and process restart.
- The native report pins the binary hash. Three full Appearance captures are
  paired with the original Electron screens in `visual/look-comparison`.

Source data can be reproduced with `node rust/scripts/record-look.cjs`. There are
no new dependencies. Actual message color/background behavior remains connected
to the existing native palette methods; presenting the Default swatch does not
change Basalt's current default message color.

Open differences include animation/gliding/hover, exact focus-visible styling,
cross-window preference notifications, row spacing/fonts and picture controls.
This unit does not assert complete Appearance parity or non-Linux GUI coverage.
