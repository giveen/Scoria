# Native main/sidebar header

This bounded unit replaces the native header's text glyphs with the unchanged original SVG shapes. The Source constructors are extracted into `assets/header-icons.json`; a differential test reruns the actual original classes and checks that extraction. The public GPUI SVG renderer paints one retained image per control, at the window's actual scale. Old animation frames are released rather than saved under ever-growing SVG atlas keys.

`header_chrome.rs` reproduces IconButton's 230/27 press spring, each subclass's hover/state springs, the 32ms delta cap, 8ms integration substeps and settling thresholds. Search tilt, add/close/settings rotation, usage needle, sidebar split/pane and browser meridian/fill use the original attributes. Workspace underline motion uses its separate 440/30, 320/28 and 520/34 springs, magnet pull, elastic stretch and reduced-motion behavior. The differential oracle executes 96 icon frames and 11 workspace frames against unchanged Source methods. The app consumes GPUI's public reduced-motion flag; an OS-preference bridge remains a separate platform task.

Controls retain real app commands, accessible labels from the original dictionary, visible keyboard focus and a single activation path. Space/Enter use GPUI click synthesis. Workspace Home/End/arrows keep focus on the selected tab. Pointer-up outside, leave, keyboard blur, window deactivation and hiding clear press ownership. Presentation bookkeeping and geometry measurements do not change conversation/tool state during paint.

The sidebar header/footer stay outside the scrollable list. Default sidebar width follows `max(240, round(viewport × .173))`; the existing 440 logical chat and 970 split requirements remain. When the sidebar cannot dock, its toggle opens the real list at Source's x14/y48/bottom14 placement. Outside presses and Escape close that owner-bound peek. Existing split/drop and effort/economy geometry now use the actual sidebar width.

Actual Electron computed styles establish Linux desktop main y0, sidebar y−8/header y10, 30-point main islands at y11, x8 on the left and right14 on the right. The main frame uses a paint-only contour, preserving Source's geometry without a layout border. The transcript keeps Source's 56-point first-message clearance. Its typography and action layout are independently owned follow-up work.

Later Source CSS overrides matter: main glass is ultimately 20% white with a uniform 16% dark rim, or the four-stop light rim, and Notes is yellow glass with 12-point/650 count text. The native implementation uses those fills/rims rather than the earlier overridden 13% rule. Actual CDP font probes resolve header labels to Noto Sans on this Linux host.

Notes badge reads/decryption run on the background executor after open/unlock, completed turns and routine-result reloads. The worker owns a short-lived zeroizing key snapshot. Publication checks the active owner, lock metadata, current key fingerprint and unique cancellable generation; reset/drop/relock and a newer save discard stale work. Shelf/save paths reuse their already loaded body without another badge read. The accessor performs no I/O. Four additional tests cover worker decryption, failure, cancellation before decryption, owner/unlock changes and reset-generation collisions. Counts preserve Source JavaScript truthiness, string conversion and whitespace semantics. The physical fixture includes a real encrypt/unlock transaction and protected workspace navigation, in addition to a deliberately invalid locked record that can never unlock. No host profile or account is accessed.

Removing the invented main `•••` button required retaining the existing actions through owner-checked sidebar right-click and Shift+F10. A busy Quick/pane/routine route or unlock gate cannot open this window's menu for a different chat. Closing that menu restores its row focus. This retains the existing functional menu; it does not attest Source's anchored row-menu presentation.

The async badge revision records its fresh 36 physical checks and binary `dc6c6ae921c31c492d0a2d03b0e7c9650a2e8b026a7181799503aa528c8285bb` in `visual/native/header-smoke-v2/report.json`; v1 evidence is retained independently. Six native/core tests cover the unchanged Source oracle, extracted assets, geometry/coercion and actual GPUI SVG ink at rest/animated states, plus four async badge lifecycle tests. All-target Clippy and Windows GNU all-target compilation pass. `visual/header-original/report.json` records nine actual Electron frames, source hashes, geometry, computed styles and actual fonts, with no renderer errors or blocked requests. `scripts/compare-header.py` verifies these hashes and pairs unaltered complete frames in `visual/header-comparison-v2/index.html`; its manifest keeps `full_parity_attested: false`.

Remaining required work is explicit: live backdrop blur/saturation/brightness; Source label tracking/bloom and color easing; notes arrival/count pulses and exact ink-mass centering; manual sidebar width persistence, drag/snapping/bones and peek entry/exit animation; per-chat Routines popover; Mini owner; docked browser/live state; inactive-workspace activity indicators and busy-workspace handoff; Usage peek and Source row-menu placement. Transcript/composer/sidebar body differences remain visible in the complete comparisons. Linux X11/lavapipe physical checks and Windows GNU compilation do not establish Windows/macOS physical parity.

## Verified pause checkpoint

The v2 header snapshot was independently applied over `7801760`, excluding the
unfinished MCP-card, helper and Desk work. Its full Rust all-target suite,
formatting, Clippy with warnings denied and Windows GNU cross-check pass.
Notes badge file reads/decryption now run on the background executor; cancelled,
replaced, locked and stale-key results cannot publish a count. Four worker/cache
tests cover cancellation, generation reuse, owner/lock checks and actual crypto.

The integration executable
`dc6c6ae921c31c492d0a2d03b0e7c9650a2e8b026a7181799503aa528c8285bb`
passes 36 physical header checks. Its nine raw Source/native pairs and exact
hashes are in `visual/header-comparison-v2`; the report is under
`visual/native/header-smoke-v2`. This integration pin includes other working-tree
changes; the isolated snapshot's Rust checks are recorded separately and are not
represented as an independent GUI rerun.

The same integration pin passes the critical row-menu regressions: 23 password,
43 message-edit, 19 export and 43 approval checks. The physical helper targets
an explicit fixture chat and refuses ambiguous/protected owners without a known
visible title. It uses the real sidebar context menu instead of the removed
invented main menu. Exact encrypted-store/history assertions remain. Broader
chat-tree/fork/Ask/photo/full-state smoke retargeting remains local and unverified.
