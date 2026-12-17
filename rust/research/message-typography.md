# Transcript typography checkpoint

The actual Electron Chat renderer confirms 16px message text at 1.65 line height
(26.4px), assistant weight 600, user weight 400, 24px first-level headings and
20px user-bubble corners with an 80% maximum width. Chromium's rendered-font API
identifies Noto Sans Regular/Bold and DejaVu Sans Mono on this Linux display.
The three-theme Source capture stores computed styles and original screenshots.

Native chat rendering now selects a dedicated Markdown typography profile.
Skills document previews retain the existing document profile. Code blocks
explicitly retain normal weight while assistant prose inherits weight 600.
User messages keep their literal content, line breaks and existing theme/custom
colour selection. The two transcript integration changes select the new profile
and the Source 80% user-bubble maximum.

Independent binary
`b40d45ba5de6d63a06997889a6296613076e75aeb915eb8496489b2fdb4002b8`
passed all 15 private-profile physical checks across Basalt, dark and light.
Reading each saved transcript preserved the stored message bytes. The Markdown
regression tests, all-target Clippy and formatting also passed. The raw Source
and native three-theme screenshots are paired in
[the comparison gallery](../visual/message-typography-comparison/index.html),
with report/image hashes and the exact binary pin.

This checkpoint covers typography, rather than complete transcript parity.
Visible remaining differences include action rows, heading tracking/margins,
inline-code decoration, header/sidebar/composer structure, and existing native
light-theme bubble/code-card colours. Renderer antialiasing is not normalized.
