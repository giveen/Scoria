# Scoria GPUI migration decisions

## ADR-001: Native replacement with the original retained as reference
Status: accepted by task scope (2026-12-15).

The requested end state is a fully implemented GPUI replacement for Electron on a separate branch. The working branch is `codex/gpui-port`, based on `dd96ef9`. Rust owns native rendering and interactions. The original stays runnable for behavior and screenshot comparisons until parity is demonstrated. A webview wrapping the original does not satisfy this goal.

## ADR-002: Preserve observable behavior and data
Status: implementation baseline (2026-12-15).

Keep existing features, settings, model/provider semantics and JSON formats. Use isolated profiles for capture and tests. Do not write to the user's Electron profile during development. Report incompatibilities rather than silently discarding credentials, protected chats or unsupported features. No model requests during screenshot capture.

## ADR-003: Pin the GPUI API
Status: implementation baseline (2026-12-15).

Use the published `gpui = =0.3.0`, lock transitive versions in Cargo.lock, and verify on Linux locally. Windows and macOS packaging must be separately verified; a Linux build does not prove them.

## ADR-004: Verification is a completion requirement
Status: accepted by task scope (2026-12-15).

Capture actual Electron and GPUI windows with matched fixtures, theme and viewport, inspect the images, and record visual differences. Exercise controls and persistence in addition to screenshots. Never equate a drawn control or a passing compile with a fully implemented feature. The migration map distinguishes implemented, verified and open work.
