# Native Appearance picture controls

The existing native Backdrops store, private-path checks, bounded image decoding,
thumbnail cache, file picker and per-theme selection now have the source's compact
38px tiles. No picture shows the chat ground with a diagonal line; Add uses a
square plus tile. The selected picture has the outer ring, and each picture has
a corner Remove control shown on hover or keyboard focus. The row caption names
the resolved theme and current picture on one line.

The radio group has one selected tab stop. Arrow keys wrap through No picture and
the cached pictures; Add and Remove keep their normal button behavior. Removal
still uses the existing transactional store path and clears both theme picks.
Invalid saved picks display No picture, as the original Backdrops.get does.

Validation:

- The actual original PictureSettings key handler matches 1,456 Rust cases across
  every supported tile count, keys, selections and button/tile target kinds.
- Five existing Backdrops tests cover storage, privacy, limits, cropping and
  durable per-theme selections.
- Eight private native checks use the real GTK picker, persist a red image,
  restart, exercise Light/Dark independence and arrow wrap, then remove it.
  The binary hash is pinned in the report. Actual native screenshots show both
  controls and the red chat background.
- Three complete native Appearance captures are paired with the unchanged
  Electron baselines in `visual/picture-controls-comparison/index.html`.

There are no new dependencies. This unit reuses existing image storage and
loading. Motion, exact focus-visible styling, transient status-message timing,
cross-window preference updates, picture transitions and non-Linux GUI remain
separate work. Fonts, row spacing and settings scrolling also still differ.
