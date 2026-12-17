# Full reference matrix review

The [gallery](../current-port-comparison/index.html) compares all 68 original
reference images against actual native X11 captures. The matrix includes all
settings tabs in Basalt, dark and light themes, provider details, conversation,
split, calendar, notes and composer overlays. Every pair still requires behavioral
validation; a matching filename or pixel metric is not a feature pass.

The [initial matrix report](capture-report.json) pins binary
`5e24caf0c4fef90984501e99692737d934ef3a402017a08fd5cd40b14ffb61fb`.
The nine contact sheets were visually inspected, followed by full-size inspection
of settings, skills, the picker, search and routine forms. That inspection found
two capture mistakes: Search opened over an empty profile, and Routine captured
the list rather than Add routine. The harness now opens Search over the saved
fixture conversation and clicks Add routine. Those two views were recaptured in
the [route report](../current-port-routes/capture-report.json), which records its
own binary hash. The gallery uses these corrected views through
[explicit pair overrides](../current-port-pairs.json); the initial screenshots
remain as evidence of the earlier capture, not equivalent final views.

| Area | Observed required work |
| --- | --- |
| Shell and composer | Icon shapes, project/sidebar backgrounds, workspace controls, toolbar placement, bubble padding and message-action presentation differ. |
| Settings frame | Most tab routes exist, but fonts, line heights, buttons, dividers, card spacing and light-theme shadows differ. Bottom captures have different content heights/scroll positions. |
| Rules | Original translation controls, rule cards, Claude Code import and rules-file controls are absent from the current native screen. Full rule/hook behavior remains required. |
| Appearance | Original theme illustrations and transparency controls are missing; thumbnail, width, size and animation controls do not yet share the source presentation. |
| About | Original diagnostic-copy and support/release/source action cards are incomplete. Native engine information must describe GPUI truthfully. |
| Providers | OpenCode cards are closer to source. Other providers still use generic forms and differ in branding, authentication state, key handling presentation and controls. Real account evidence is separate. |
| Models / effort / economy | Native controls have functional checks but differ substantially from source placement, blur, drum animation and arc presentation. |
| Routines | Corrected capture now shows the editor. Its full-page layout and missing model/effort controls differ from the original chat popover. |
| Notes / skills / search / chat menu | Native overlays differ in anchors, card geometry, fields, styling and available actions. Search now uses a comparable saved-chat fixture. |
| Calendar and split | Both are rendered, but calendar dates/layout, icons, focus controls, sidebars and split spacing differ. Date-sensitive fixture content also differs from the original capture date. |
| Media / forks / permissions | Dedicated reports cover interactions not present in the original empty matrix. They retain separate pinned hashes and do not become passes merely because this matrix is complete. |

The short-field padding defect found during this review is fixed separately and
verified with the 15-check MCP form workflow. No feature or appearance difference
listed here has been waived. This review does not establish full implementation.
