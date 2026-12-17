# Owned rendered plan proof

`browser/proof.rs` runs a separate short-lived Chrome/Chromium instance using a
fresh, private profile. It never borrows the user's working browser tabs or
profile. The normal native Browser path keeps its existing defaults; proof-only
cancellation/policy state is absent there.

The helper uses the original `desktop/proof.js` viewport sequence: phone
390×844/mobile, then desktop 1440×900; light and dark at each size. It waits
900 ms after load and 350 ms after each media/viewport change, then requests
actual CDP JPEG screenshots at quality72 and maximum width720. Each returned
picture is bounded, validated as JPEG, and checked against its requested
viewport. Console errors are collected with the Source eight-error limit and
300-unit message budget. HTTP503 is a failed preview, HTTP404 remains visible.

The existing Browser download denial remains active. Proof-only root auto-attach
pauses and closes other page targets before resuming their scripts, and main
document Fetch interception admits only loopback HTTP(S) and HTML physically
inside the project, excluding private roots/aliases. Safety command errors fail
the preview. Launch and protocol operations check the current cancellation flag
and deadline; disposal kills/reaps the owned process group and removes the
one-off profile. No detached `spawn_blocking` task or HTTP-only preview is used.

There is an explicit compatibility difference: the unchanged Electron Source
registers `will-navigate` but not `will-redirect`; its actual owned HTTP302 test
reaches a denied 127.0.0.2 loopback peer. The native interception refuses that
navigation before contact. This strengthens the intended project admission
boundary. No external website is contacted in the test. The comparison manifest
therefore states `fullParity:false`; it does not misrepresent the redirect result
as Source-identical behavior.

`smoke-proof-glimpse.py` runs the actual unchanged Source helper under Electron
and the native example on a private Xvfb display, using software rendering and
owned loopback servers. Both DBus addresses are poisoned private paths. Homes,
profiles, caches, sessions, downloads and temporary state are disposable. Source
Electron needs the early `--no-sandbox` switch in this fixture; adding that switch
only after startup caused shared-memory renderer failures. Failed attempts were
not accepted as proof. Production Browser options retain the normal sandbox.

The final physical renderer harness passes 33 checks, including download denial,
popup/redirect admission, cancellation, and profile cleanup. The two focused
proof-browser ownership tests and all four unchanged real-browser regression
tests pass, including the standard-sandbox regression. All-target Clippy with
`-D warnings` passes.

Final fixture binary SHA-256:
`d6b81b1569b84fa08934944b1e44043156946475d11577371544b0c3845af668`.
The 33-check report SHA-256 is
`d1164b7fd201b1e5c04f10196409ed20666e94863027ceccd8e026c66ee5cdff`;
the four-pair manifest SHA-256 is
`0638ff351b47b7549c0d06576cdca1bcabf6f57d41435b56b0593c72722bf7e4`.

The four raw Source/native JPEG pairs match byte for byte for this fixed fixture;
this is not a general cross-platform/font/website rendering claim. The generated
`visual/native/plan-proof-glimpse/index.html` and `comparison.json` retain raw
filenames, dimensions, hashes, source pin and exact native binary hash. A separate
owned fake-browser startup test verifies cancellation, profile removal and that
the recorded owned process PID is reaped. No account or inference service is used.

The live-plan UI installs the typed callback separately, alongside tool-free
resolved-model judging. Conversation-owned server discovery remains subsequent
caller work.
The frozen IO core itself does not claim those caller integrations merely from
the callback API.

Independent review rebuilt the selected combined checkpoint over `c00b795`.
The fixture SHA-256 is
`36ea760a95079604afb0e0e688ca1532a1c5824dcb96647de077148a8481a24a`;
all 33 actual-renderer checks passed, including the four identical raw JPEG
pairs. The refreshed gallery and report identify this exact fixture binary.
