# Model catalogue and chooser checkpoint

Original owners: `src/settings/settings.js` (`collect`, `resolve`, `readHand`, `byHand`, `windowOf`), `src/ui/model-stage.js` (`build`, keyboard navigation, confirmation), and `src/chat/chat.js` (`hasHistory`, `summarizerFor`, `switchModel`).

The native catalogue preserves unknown provider metadata, source provider ordering, credential-aware availability, the 107,000-token minimum, API-only saved names and canonical IDs, and the source fallback order. Provider groups appear only when multiple providers are offered; companies appear above 12 models when every model has a group, using pinned ICU locale collation with numeric ordering and the source's case/accent-insensitive base strength. Native manual names/context live in a separate non-secret store, preserving unknown settings fields and catalogue metadata.

The original `Settings.resolve` resolves an API-only `edit-fixture` to `custom:edit-fixture` even if a separate native-only `nativeProvider` field names a missing service. Electron has no such native ownership field. Native synthetic/manual compatibility rows honor that explicit ownership, preventing a missing saved service from routing a destructive resend to another provider. Actual source catalogue IDs and API aliases keep the original resolution contract. Empty native saved model requests reject before history mutation.

All credential reads and generic credential saves run on background workers. Saves reuse the serialized per-profile/provider revision gate. The in-memory provider map is shared with Quick peers; a cleared/edited key cannot be resurrected by a slower initial read. Picker opening freshens connected catalogues with a ten-minute cache; generic replies are guarded by credential epoch and endpoint/kind/key identity. No provider lookup occurs while rendering rows.

The chooser virtualizes rows, opens the chosen company, supports directional and Tab navigation, Home/End, company collapse/expand, and 800ms typeahead including hidden company members. Rows expose translated names, context and photo/tool metadata. Model changes with uncovered history require confirmation. The larger reader writes the summary; summaries have no tools and use the existing disposable Copilot side-job path. Failure or cancellation preserves the saved history, tokens and choice; success retains the transcript and appends the compact marker before saving the new choice. Existing readonly, busy, routine, locked, provider/key/address and resend guards remain enforced.

Verification: six model-catalogue tests cover 149 original-source outputs (collection/resolve/connection, grouped DOM, locale sorting, history/window/summarizer, manual context/model overrides, and the explicit native compatibility counterexample), plus native ownership assertions. Nine related OpenCode tests retain all protocol and helper fixtures, including three duplicate pricing override counterexamples. All-target Clippy and these 15 tests passed before the final catalogue stale-reply/CLI synchronization hooks. The subsequent shared-tree rerun stopped on concurrent permission-worker lints; exact staged validation is required for the checkpoint. Physical native report `visual/native/model-picker-smoke/report.json` records 23 passed checks on binary `5e24caf0c4fef90984501e99692737d934ef3a402017a08fd5cd40b14ffb61fb`. The existing message editor regression also passes all 40 checks on binary `d0039568e0c5fb3203f75280e1d98fa1446253ffade18086dbaad0b36ca282fd` after the resolver guard.

Original screenshots and the side-by-side gallery are in `visual/model-picker-original` and `visual/model-picker-comparison`. Remaining visual work is visible: source composer anchoring, fonts, focus/background blur and drum/letter animations differ from the native centered virtual list and dim veil. Source multi-model slot selection/dock behavior and four-slot architecture remain outside this bounded catalogue/single-choice checkpoint and remain required for the full port. These are recorded gaps, not approved omissions or pixel-parity claims. Generic served-backend discovery/metadata beyond current transports, full effort fallback parity, and source foreign-model native-ledger filtering also require subsequent units.

# Canonical model disappearance follow-up

`Settings.resolve` (`src/settings/settings.js`) explicitly falls back when a
chat's canonical model is no longer offered. `Chat.modelOf` uses that resolver,
and the send path persists `model: this.modelOf(conv)` rather than the vanished
requested ID. Native `resolve_saved` now distinguishes a canonical ID belonging
to its known explicit provider from pre-canonical manual API names: the former
follows the original fallback; the latter retains provider ownership safeguards.
Four actual-source cases cover preferred, DeepSeek-first and first-available
selection. After readiness/resend validation, the native sender materializes
the effective model/provider on the chat without changing the global preference.
`scripts/smoke-native-model-fallback.py` exercises two real turns for both a new
chat and an existing project chat against an owned HTTP peer, including on-disk
canonical choice and unchanged global preferences. Its report pins the binary.

Follow-up verification: seven catalogue tests pass, including four new original
resolver outputs. All-target Clippy passes. The two-turn native report records
six checks on binary `3ccebfb776d95b251c2f27b50c1a9b01ee05e43703ceeb532bd3fc4e42c7d1e2`.
The existing editor regression passes all 40 checks on binary
`eda867066638c02c2259df25443a09a7ff49741c95174ab77d41d8934c6b6ae3`,
including missing-provider/model/key/address protection before history mutation.
Its legacy project records retain `folders: []`: the sidebar unit independently
restores original `Library.load` automatic project registration, and fixture
navigation now selects the actual title rather than a fixed sidebar coordinate.
