# Rules measured inputs, gestures and authoring

This unit follows the unchanged Source `RulesSettings.onPointerDown` and model-authoring callbacks in `src/settings/settings-rules.js`. It does not attest full Rules presentation parity.

## Inline fields

Rules inline tokens now use the real window text system, selected font family/weight and actual zoom to measure their shaped ink. Their width includes the existing input caret-scroll margin and padding. They can grow to the available block width; the previous character-count estimate and arbitrary 340-point cap are removed. Global input defaults are unchanged.

The real GPUI input test covers ASCII monospace, proportional text and Unicode at 80%, 100%, 125% and 200%. It checks the first glyph, left pointer mapping, zero horizontal scrolling and visible caret. The other Rules input tests retain wrapped Unicode auto-height, pointer selection and IME coverage.

## Owned manual gesture

Rules now use public GPUI canvas/window event registration rather than the framework's generic drag threshold. As in Source, a block lifts at an absolute vertical movement of five design points; horizontal movement alone does not lift. The destination compares the dragged block's original center plus vertical movement with its siblings' original centers. Preview geometry is bounded to the Rules page.

The gesture owns its originating entity, edit epoch and immutable serialized list. Releasing consumes it before dispatching a reorder. Input/button mouse-down exclusions remain in place. Navigation, window hiding/deactivation/resizing and replacement of the current edit cancel the gesture. No private platform handles or additional GPUI vendor modifications are used.

Seven pure cases compare the unchanged Source pointer method with the native threshold and frozen-center helpers. The physical script exercises below-threshold, exact-threshold, no-neighbor-crossing, horizontal-only and actual persisted reorder at each of the four sizes.

## Authoring and metadata

The owned loopback peer supplies actual streaming completion responses through the production authoring pipeline. The physical workflow composes from words, revises a draft before its first save, explicitly turns it on, revises the saved rule, adapts pasted Claude Code input, quits during a held request, restarts, and rejects invalid model output after the Source's three bounded attempts. Every request has no tools and a 1200-token limit. No external model, account or effect is used.

Draft save retains the app-owned editing identity (or creates one when it is falsy), matching Source `keep`. Pasted import receives a fresh identity through the Source-compatible import helper. Programmatic widget synchronization uses external-text updates rather than generating a user edit event, so a hidden previous action input cannot add a `prompt` field to a newly adapted `log` action. Switching single/multiline input modes recreates that input; single-line CR/LF normalization remains intact.

Compose shows Source's building message. Successful revise/adapt shows its operation-specific feedback; operation failures use the corresponding localized prefix. Temporary words/pasted presentation is not invented as saved rule metadata. There is no new Cancel button: the held-request cancellation test uses actual application quit.

## Evidence and limits

The retained PNGs are unaltered frames from disposable owned Xvfb profiles using software rendering and poisoned external buses. The clipboard probe requests only the fixture's private X11 clipboard and refuses to run without its owned X server.

The final isolated binary `0cc21e6d165bcb0fdecbfe39b036387d21c7d249d1bfa09b4ed12f1a261ca7bc` passed 54 physical checks: authoring 12, gestures 20, editor 11 and shared settings 11. Its fresh reports are in the corresponding `rules-authoring-checkpoint`, `rules-gesture-checkpoint`, `rules-editor-controls-checkpoint` and `settings-frame-controls` directories. Fifteen Source/native pairs in `rules-comparison` now reference this same isolated binary, with no missing reference states.

The broader editor run caught a settings-focus regression: newly focused menu handles were mistaken for background focus, and the Rules menu was outside the dialog's focus subtree. Initial focus now changes only from the app/root handle, and the popover is a child of the modal. Real model/When keyboard selection and the settings Tab/Enter tests pass together.

This unit does not resolve real backdrop blur, spring/deck/reorder animation, the full Source block-clone drag preview, settings scrollbar/edge fades/responsive layout, historical date locale formatting, or physical Windows/macOS Rules coverage. The generic preview remains a bounded label rather than a duplicate editable subtree. Full Rules presentation parity is not attested.
