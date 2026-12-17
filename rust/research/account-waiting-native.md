# Account waiting wave and Antigravity presentation

This follows the functional Antigravity checkpoint. Its original frozen proof
remains in `visual/native/antigravity-card-smoke`; the new presentation proof uses
`visual/native/antigravity-card-visual` and a separate original capture directory
`visual/antigravity-card-original-visual`.

`waiting_text.rs` renders the original account waiting background through native
shaped glyph masks. The source is `media-settings.css:2491–2497` and
`shell.css`'s `compact-wave`: 1900ms, cubic-bezier(.45,.05,.55,.95), a 250%-wide
background moving from 100% to 0%, with .58/.14/.58 alpha stops at 34/50/66%.
The gradient is evaluated at physical-pixel centers and clipped across each
glyph. It is not a uniform opacity pulse, an HTML overlay, or a CSS-rendering
claim. GPUI supplies shaping, font fallbacks, glyph rasterization and clipping.
Long captions truncate at grapheme boundaries with an ellipsis.

Both native Copilot and Antigravity cards use the same component. GPUI's owned
`AnimationExt` requests frames while the component exists; no detached timer,
task or global animation service is added. The component respects GPUI's
reduced-motion flag. Production OS-to-GPUI synchronization of that flag is still
an outstanding platform bridge: the owned fixture sets the actual App flag,
and this checkpoint does not claim that the user's OS setting is wired already.

The actual original browser was sampled by pausing its CSSAnimation and setting
`currentTime`, then reading computed background positions at 25 times, including
the next iteration. The captured values, original stylesheet hashes, theme
tokens and layout geometry are retained in `tests/support/account-waiting.json`.
`record-account-waiting.py` regenerates that record from the actual isolated
Electron report. Two tests compare the native curve/repeat, gradient extrema,
nonfinite bounds, raw foreground/success/danger theme values and retained row
geometry with that evidence.

The original computed account row is **36px** in both idle and waiting states;
its 34px button is centered inside it. The original key row starts at
390.546875px in both cases. This fixes the earlier native waiting-row collapse.
Source provider rows have 14px vertical padding; the native dedicated card now
uses it, with label 15px/22.5px, title 27px/31.05px, subtitle 13px/18px and
lead 13.5px/20px. The exact Source BACK SVG uses its own approved asset and
16px box, 4px gap/padding, rather than a text chevron. Key/address fields request
13px/18px installed monospace typography. Account-control width follows its
contents, preserving the Source 260px key field with a naturally sized button.

Connected counts use the original success token. Refusals use the original danger
token, a right-aligned status up to 260px wide, with the Source 16px right inset
and 6px top margin. Colors are taken from actual light/dark/Basalt CSS variables.

The real component fixture (`account-waiting-fixture`) has no provider service,
CLI or account access. It requires an owned profile and a software GPU adapter.
Its paint-frame counters establish live animation, removal, reduced motion and
resume; the physical harness also compares unchanged full-frame pixels. The
recorded initial run rendered 44 live frames during sampling, zero after removal
and zero with reduced motion; all eight checks passed. Final exact binary hashes
are in `visual/native/account-waiting-smoke/report.json`.

The full account-card harness retains its guarded official-protocol fixture and
adds raw-pixel checks for green counts, red/right status, unchanged idle/waiting
key-row position, and genuine navigation overlap before a delayed login is
applied. No installed CLI, real account, paid inference, host credential service,
or host desktop is used. Source and native raw full-frame PNGs remain unaltered.

The final app pin `f0c705673c819e7cb88de501a08aad83f2c0ff1fc7c5ef3561fd37ff511be725`
passes 34 Antigravity card checks and all 31 existing Copilot card checks. The
five-pair gallery is `visual/native/antigravity-card-visual/index.html`; its
`comparison.json` records exact full-frame hashes, source geometry/timing and
binary identity. The Source executable-address field is populated from the
owned native fixture report, so paired field values match without invoking agy
from the original Electron capture.

Remaining differences are explicit in the new gallery: title letter spacing is
still GPUI's default rather than the original -.01em, shared glass is an opaque
fallback instead of live blur, and each platform owns font/input rasterization.
Those are not hidden by a pixel-identity assertion.

Root independently rebuilt the selected checkpoint over `c76a34c`, excluding
parallel plan, proof-reader and scrollbar work. The exact app SHA-256 is
`59ed8c8719df7ed5016b89d2e26eb26e7cec74073b70c817ad6cec058dcd801a`.
All 34 Antigravity and 31 Copilot physical checks passed. The separate shared
component SHA-256 is
`1e40aa75dd63cc18f2ad7c24c3f471e71557a53e909dd2a0d454f7ba4c382036`;
all eight checks passed with 43 live frames, zero hidden frames and zero
reduced-motion frames. Focused account tests, all-target Clippy, formatting and
Windows GNU all-target checking passed against that same selected source tree.
Fresh original frames use this run's inert fixture address for comparison.
