# Rules measured inputs, gestures and authoring

This unit follows the unchanged Source `RulesSettings.onPointerDown` and model-authoring callbacks in `src/settings/settings-rules.js`. It does not attest full Rules presentation parity.

## Inline fields

Rules inline tokens now use the real window text system, selected font family/weight and actual zoom to measure their shaped ink. Their width includes the existing input caret-scroll margin and padding. They can grow to the available block width; the previous character-count estimate and arbitrary 340-point cap are removed. Global input defaults are unchanged.

The real GPUI input test covers ASCII monospace, proportional text and Unicode at 80%, 100%, 125% and 200%. It checks the first glyph, left pointer mapping, zero horizontal scrolling and visible caret. The other Rules input tests retain wrapped Unicode auto-height, pointer selection and IME coverage.

## Owned manual gesture

Rules now use public GPUI canvas/window event registration rather than the framework's generic drag threshold. As in Source, a block lifts at an absolute vertical movement of five design points; horizontal movement alone does not lift. The destination compares the dragged block's original center plus vertical movement with its siblings' original centers.

The lifted preview is a frozen visual clone of the dragged block, rendered above the Rules page from the same rule data and current inline input text: icon, localized words, tokens, field values, sublines, code/prompt areas and action extras stay in place. The original block keeps its layout slot but is hidden; crossed siblings shift by the dragged block's original height plus the 14-point gap, matching Source's stepped-aside layout. Source translates the block only vertically with the grab offset preserved and uses no auto-scroll; the native overlay follows that Y offset and clamps its geometry to the Rules page because it sits outside the scroll container. The clone gets the Source lifted inset border and 14/34-point shadow, grab/open-hand cursors, and the panel-wide grabbing state through the overlay hit target. Source's `scale(1.02)` is a CSS group transform and GPUI `Div` exposes no group transform without a vendor patch, so the clone keeps source geometry and scale is the explicit remaining difference.

On release (including a lift that does not cross a neighbor), Source redraws and settles the placed block from the lifted point with `cubic-bezier(0.34, 1.32, 0.64, 1)` over 420 ms while fading the 12/30-point 0.25 shadow. Native stores the drop offset, computes the reordered top from the frozen boxes/gap, and applies that same spring to translation and shadow; reduced motion skips the settle. `rules_drag_placed_top`, sibling-shift and preview-origin helpers are pure and tested separately.

The gesture owns its originating entity, edit epoch and immutable serialized list. Releasing consumes it before dispatching a reorder. Input/button mouse-down exclusions remain in place. Navigation, window hiding/deactivation/resizing and replacement of the current edit cancel the gesture and any settle. No private platform handles or additional GPUI vendor modifications are used.

Seven pure cases compare the unchanged Source pointer method with the native threshold and frozen-center helpers; additional native unit cases check sibling shifts, reordered placement tops (varied heights), page clamping and spring overshoot. The physical script exercises below-threshold, exact-threshold block-clone lift, no-neighbor-crossing, horizontal-only and actual persisted reorder at each of the four sizes.

## Authoring and metadata

The owned loopback peer supplies actual streaming completion responses through the production authoring pipeline. The physical workflow composes from words, revises a draft before its first save, explicitly turns it on, revises the saved rule, adapts pasted Claude Code input, quits during a held request, restarts, and rejects invalid model output after the Source's three bounded attempts. Every request has no tools and a 1200-token limit. No external model, account or effect is used.

Draft save retains the app-owned editing identity (or creates one when it is falsy), matching Source `keep`. Pasted import receives a fresh identity through the Source-compatible import helper. Programmatic widget synchronization uses external-text updates rather than generating a user edit event, so a hidden previous action input cannot add a `prompt` field to a newly adapted `log` action. Switching single/multiline input modes recreates that input; single-line CR/LF normalization remains intact.

Compose shows Source's building message. Successful revise/adapt shows its operation-specific feedback; operation failures use the corresponding localized prefix. Temporary words/pasted presentation is not invented as saved rule metadata. There is no new Cancel button: the held-request cancellation test uses actual application quit.

## Evidence and limits

The retained PNGs are unaltered frames from disposable owned Xvfb profiles using software rendering and poisoned external buses. The clipboard probe requests only the fixture's private X11 clipboard and refuses to run without its owned X server.

The final isolated binary `0cc21e6d165bcb0fdecbfe39b036387d21c7d249d1bfa09b4ed12f1a261ca7bc` passed 54 physical checks: authoring 12, gestures 20, editor 11 and shared settings 11. Its fresh reports are in the corresponding `rules-authoring-checkpoint`, `rules-gesture-checkpoint`, `rules-editor-controls-checkpoint` and `settings-frame-controls` directories. Fifteen Source/native pairs in `rules-comparison` now reference this same isolated binary, with no missing reference states.

The broader editor run caught a settings-focus regression: newly focused menu handles were mistaken for background focus, and the Rules menu was outside the dialog's focus subtree. Initial focus now changes only from the app/root handle, and the popover is a child of the modal. Real model/When keyboard selection and the settings Tab/Enter tests pass together.

This unit does not resolve real backdrop blur, the remaining spring/deck/reorder animations (added-block fly-out, adapt turn-over and wall insertion), Source's 1.02 lifted group scale, settings scrollbar/edge fades/responsive layout, historical date locale formatting, or physical Windows/macOS Rules coverage. The drag preview is a passive duplicate of the editable subtree's rendered content rather than a second interactive widget tree. Full Rules presentation parity is not attested.

## Block-clone drag preview checkpoint

The lifted preview now renders the full dragged block content in the overlay: icon, localized words, field/operator/shell tokens, live input text (normal and wide code/prompt fields), sublines, command extras and the remove glyph. Crossed siblings shift with the Source gap; the original slot stays hidden without changing layout. The clone keeps the exact captured width/minimum height, lifted border/shadow and ClosedHand cursor; below-threshold movement still produces no visual change. Release settles both moved and unchanged blocks from the drop point with the 420 ms Source spring and fading 12/30-point shadow; reduced motion skips it.

Focused native tests pass 4/4 (`ui::rules_view::tests::drag_*`): the existing unchanged-Source pointer differential plus sibling-shift, reordered-placement geometry, page-origin clamping and spring-overshoot cases. The updated physical script passed 20/20 checks at 0.8, 1.0, 1.25 and 2.0 app sizes on an isolated debug build with SHA-256 `88dab24c1075c03989e36e7d4925849eb566dc1051f1a32ffd99ecf56db660f5`: hover and below-threshold frames are pixel-identical, a five-design-point lift changes the clone across the block width, horizontal drag never reorders, a lift without crossing keeps order, and crossing the frozen neighbor center persists reorder. The script now checks hover/below identity and lift diff width instead of the former generic label color. Output was kept in the system temporary directory so no shared visual report was overwritten by this checkpoint.

Still open from this preview: Source's 1.02 scale group transform, full editable-clone interaction (the clone is passive), real glass/blur, remaining deck/turn-over/reorder animations and Windows/macOS physical checks. The clone is clamped to the Rules page because the overlay sits outside the scrolling content; Source relies on scroll-view clipping and has no auto-scroll.
