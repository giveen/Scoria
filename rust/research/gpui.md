# GPUI implementation research

Investigated 2026-12-15 against the official project and local Linux toolchain.

## Dependency and entry point

Use published `gpui = "=0.3.0"` and `gpui_platform = "=0.3.0"`, with Cargo.lock committed. The current Git revision investigated was `50f2c28048ae1bd355b02e6791bb9938667927b2`; the reference checkout is `/tmp/scoria-gpui-reference`. Avoid a moving Git branch: the framework is pre-1.0. The platform implementation moved into its own crate. Entry point is `gpui_platform::application().run(|cx: &mut App| ...)`; open windows using `cx.open_window(options, |window, cx| cx.new(...)).detach_and_log_err(cx)`.

Sources: [official Cargo manifest](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/Cargo.toml), [platform manifest](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui_platform/Cargo.toml), [hello world](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/examples/hello_world.rs).

The current upstream minimum-build combination is:

```toml
gpui = { version = "=0.3.0", default-features = false, features = ["image"] }
gpui_platform = { version = "=0.3.0", default-features = false, features = ["x11", "wayland"] }
```

For maximum default upstream behavior, plain pinned dependencies work. The platform Linux crate enables font rendering through its wgpu renderer. Its system requirements include XKB and the selected window-system libraries. Local `pkg-config` succeeded for xkbcommon 1.13.1, X11 1.8.13, XCB 1.17.0, Wayland 1.26.0, fontconfig 2.17.1, FreeType 26.6.20 and Vulkan 1.4.357. Local GTK3 3.24.52 and WebKitGTK 4.1 version 2.52.6 are also available.

**Actual build risk:** installed Rust 1.98.1 failed compiling published `gpui-macros` 0.3.0 at `derive_inspector_reflection.rs:169`: `str::trim_prefix` is unstable (`E0658`). Use a current supported toolchain or a narrowly documented dependency patch; do not suppress the failure or report the app built. The official README says it tracks the latest stable Rust rather than a fixed MSRV.

Sources: [Linux backend manifest](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui_platform_linux/Cargo.toml), [official status](https://github.com/zed-industries/gpui#pre-10-status). Local environment facts came from `pkg-config`, `rustc --version`, and an actual `cargo check` on the new application manifest.

## Text input

GPUI supplies native text-input interfaces rather than a ready-made DOM textarea. The official input example implements `EntityInputHandler`, UTF-16 selection translation, marked text, text queries, geometry, mouse selection, clipboard and `ElementInputHandler` registration. Merely appending key events loses IME, composed Unicode, OS selection and accessibility. The example is single-line; Scoria needs multiline wrapping, Submit/Change events, undo/redo, line navigation and masked credentials.

The port's reusable `rust/app/src/input.rs` adapts that official example. Constructor: `TextInput::new(placeholder, multiline, cx)`. Call `input::init(cx)` once for scoped key bindings. API: `text()`, `set_text(value, window, cx)`, `clear(window, cx)`, `set_colors(text_rgb, muted_rgb, cx)`, `set_masked(bool, cx)`. Subscribe to `InputEvent::{Change, Submit}` with `cx.subscribe`. Enter submits; Shift+Enter inserts a newline when multiline. Masked fields don't copy credentials to the clipboard. The input preserves grapheme deletion, IME marked ranges and UTF-16 native offsets.

Source: [official input example](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/examples/input.rs).

## Scrolling, assets and rendering

Scrollable containers need stable `id`, `overflow_y_scroll()` and `ScrollHandle` with `track_scroll`. `uniform_list` virtualizes uniform-height entries with a range callback, fitting the chat sidebar; varying message heights need GPUI's variable list or a scroll container. Use stable chat/message IDs rather than render positions to avoid resetting state.

SVG icons use `svg().path(asset_path).size(...).text_color(...)` with an application `AssetSource`; `load` returns `Cow<'static, [u8]>` and `list` returns asset paths. Existing SVGs and image assets can be embedded by `include_bytes!`, avoiding resource paths dependent on the current working directory. `img` handles the image formats selected through the `image` feature. The official SVG example reads runtime files; packaged Scoria should embed its assets instead.

Sources: [uniform list example](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/examples/uniform_list.rs), [SVG example](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/examples/svg/svg.rs), [image feature manifest](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/Cargo.toml).

## Screenshot validation

Local Xvfb, xdotool and ImageMagick `import` are installed. An isolated X11 display can run both Electron and GPUI at identical client dimensions, DPI and fixtures. Capture the actual window using `import -window <id> image.png`; compare both full screenshots and cropped settings/control regions. Set theme and language consistently and wait for finite animations to settle. Pixel differences are expected from text shaping, so inspect layout, color, padding and functional state, while reporting measured differences honestly.

GPUI also offers `gpui_platform::current_headless_renderer()` with the `headless-renderer` feature, producing `BgraImage` from a `Scene`; this tests rendering primitives but does not automatically exercise complete app UI state. `test-support` supplies `#[gpui::test]` and `TestAppContext` for simulated windows and events. Headless primitive scenes are useful tests; they do not replace screenshots from the application itself.

Source: [official renderer tests](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui_platform/tests/renderer.rs), [input native selection tests](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/examples/input.rs).

## Embedded browser is a separate native integration

GPUI's official native-view example composites a live WKWebView on **macOS only** and uses platform-native unsafe Objective-C code. It does not give a portable browser widget. Scoria's browser currently has Chromium-specific behavior, DOM snapshots, document freshness, file chooser safety, file download and tab/session ownership; replacing it with a label or launching an external browser would lose those features.

Wry is a Rust WebView integration candidate: WKWebView on macOS, WebView2 on Windows, and WebKitGTK on Linux. Linux requires GTK initialization and driving GTK's event loop. Child embedding through raw window handles supports **X11 only**; Wayland requires a GTK container, which GPUI does not expose as a ready-made GTK host. This is a real design/build/test risk, not a resolved equivalence claim. A Chromium/CEF subprocess is another possible implementation but requires explicit distribution, subprocess lifecycle and automation integration research before cutover.

Sources: [official GPUI native-view example](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui/examples/native_view.rs), [Wry platform and embedding documentation](https://github.com/tauri-apps/wry#platform-considerations), [Wry child webviews](https://github.com/tauri-apps/wry#child-webviews).

## Packaging

A GPUI binary is not an Electron bundle: package the Rust binary, desktop identity, icon, licenses and required dynamic platform libraries. Existing Scoria app ID and per-user data paths must stay stable. Embedding app assets makes runtime independent of the source checkout. Linux tar/AppImage/deb and Windows installer behavior must each be rebuilt and exercised; a successful Linux development build does not establish Windows or macOS parity. The original Electron build should remain runnable as the comparison reference until native feature and behavior checks pass.

Sources: [GPUI Linux dependencies](https://github.com/zed-industries/gpui/blob/50f2c28048ae1bd355b02e6791bb9938667927b2/crates/gpui_platform_linux/Cargo.toml), existing `package.json` and `desktop/main.js` in this repository.
