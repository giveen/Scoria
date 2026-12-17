# Native Rules and Wayland checkpoint

This checkpoint connects the native Rules wall/block editor, owned compaction
hooks and reviewed public GPUI resize extension. It does not establish a complete
Electron replacement.

The isolated staged-source checkout passed 557 Rust test executions, all-target
Clippy with warnings denied, formatting, Windows GNU all-target compilation and
16 packaging tests. After the final Rules presentation/drag and Linux inset
preflight corrections, Clippy and formatting were checked again; the eight input
and three renderer tests passed. The dependency's API/cache/frontend tests were
also rerun for its final maintained patch.

The final isolated binary SHA-256 is
`bb1a456fe43f2599ca8c410cf6d6bcc60d67914a0151a685946ffccc937f864b`.
Fresh captures against that binary passed all 46 assertions: editor 11,
compaction 13, ordinary Wayland sizing 11 at each of two device scales. The
editor capture includes real condition/action dragging, input editing without
dragging, JSON import, exact project trust and keyboard/persistence controls.
The compaction run checks blocked prompts before summarization, instructions,
durable save before PostCompact and rollback-independent model-note delivery.

Fifteen unaltered native/Electron pairs and their hashes are available in
`rust/visual/rules-comparison/index.html`. Full parity remains false. Backdrop
blur, motion, locale-specific history formatting, shared settings chrome, exact
inline field sizing, the two-versus-five-point drag threshold and real Windows/
macOS GUI evidence remain open. Plans/helpers/notification hooks and broader
application features have separate remaining implementation work.

The final Linux package contains the tested executable, 655 dependency notice
entries and the exact reviewed vendor notices. Archive SHA-256:
`c2166b1c4f919fdbc63e332be38932f737041c6342dc867aad55edfe61b7b34d`.
Its manifest explicitly records packaging-time revision/dirty state; it does
not assert that the previous clean HEAD built this executable. Ordinary main
window Wayland sizing evidence does not attest Quick-window max/refit behavior.
