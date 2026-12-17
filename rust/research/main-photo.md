# Main photo viewer

The main photo viewer now lives inside the existing GPUI window. Quick keeps the
separate popup used by the original Quick renderer. The main overlay covers both
panes, dims the live UI, scales the selected picture using the original viewport
formula, and recomputes that layout on resize. Its theme colors, 44px header/footer,
blue Close pill, source-link label and chevrons follow the main source viewer.

Ownership stays with the originating pane. The viewer holds a weak owner and an
atomic media lease, never an unlocked key. Background decoding receives only the
current key and is cancelled or discarded after an owner/scope change. Closing,
relocking, changing password, handing off or dropping a pane invalidates the lease,
releases viewer images and closes its presentation. Inline close restores the
original thumbnail's logical focus even when the application window is hidden;
Quick close separately restores native parent-window activation. Direct decoded
images avoid the shared encoded-image cache.

Inspection of `src/blocks/media-embed.js` exposed a missing source privacy rule:
arbitrary Markdown image origins must wait for consent. Native now uses the same
trusted preview-host expressions, permits safe inline/owned media, and renders a
"Load photo from <host>" decision for other URLs. Clicking one grants that URL
only; unrelated untrusted URLs stay out of the viewer's navigation stack. Consent
is cleared with the chat/draft/protection scope. Markdown alt text and an enclosing
source link are preserved. Only HTTP/HTTPS source links can be opened.

Evidence:

- `app/tests/photo.rs`: eight tests, including actual original JavaScript target
  geometry, trusted-host decisions and LinkChip labels. Existing tests exercise
  OGPS1 authentication, wrong owner/key refusal, symlink rejection, cancellation,
  bounded HTTP/decoding, animated frames and source/native metadata formats.
- `scripts/smoke-native-main-photo.py`: 19 physical checks on private Xvfb/lavapipe,
  isolated profiles and an owned loopback image server. It verifies the same OS
  window, source image sizes, live resize, navigation bounds, image/backdrop presses,
  Escape, thumbnail focus restoration, zero unsolicited requests, explicit loading
  and the retained source link.
- `scripts/smoke-native-photo.py`: 27 physical Quick/protected-media checks. The main
  portion now checks the real in-page viewer, actual password UI and encrypted
  OGPS1 media, owner hide/restore and no previous green pixels after relock.
- `scripts/capture-electron.cjs --main-photo-screens`: five actual original main
  renderer captures, public shared fixtures, disposable profile, external requests
  blocked. `visual/main-photo-comparison/index.html` pairs all five. The green
  source capture characterizes presentation; native separately decrypts actual
  encrypted media. The remote source-link pair intentionally has different chat
  contents behind its frame, so a whole-screen difference is not a parity score.

The source's live 6px backdrop blur, fly/leaf/close transitions, underlying stack
selection animation and favicon treatment remain open. No snapshot-based blur is
used. Main/Quick thumbnail/card presentation still differs, and platform-specific
visual validation beyond Linux is outstanding. A Windows GNU all-target compile
check establishes compilation, not native Windows/macOS behavior or full parity.

Both final physical reports use a pinned copy of binary SHA-256
`250045922b7cde0a48fe462a29cb9639d19a87597e322ffd39fc6d922bf6590a`.
The main report SHA-256 is
`b5b27166b6e9c2c4eb6f5a17de41ad0ddfaaf9928ebb7ac933e0a58324df6e82`;
the Quick/protected report SHA-256 is
`5b506fd79f1ccbe09b4f4cae34d991e5ccb016ccc1f7ec04cc6ecf3a05cf6987`.
The scripts copy the selected executable before any launch; set
`SCORIA_PHOTO_BINARY` to repeat against an existing pinned binary.
