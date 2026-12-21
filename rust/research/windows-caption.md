# Windows caption

Source `desktop/main.js` creates a hidden Windows titlebar with Electron's native
overlay. `desktop/size.js` applies `round(36*zoom)` to that overlay; Source
`shell.css` uses a 36-page-point drag strip, label inset16, gap7, 12.5px semibold
Scoria name at raw foreground opacity.5 and a 12×13 Ghost at opacity.78. The native
symbol color is a separate `--titlebar-symbols` value, not native Palette.muted.
Dark/light/Basalt/system mappings and all10 saved zooms match100 Source CSS/module
cases. Visibility excludes Quick, peer panes and fullscreen.

The native Windows main window now requests supported transparent TitlebarOptions
and draws the strip with design lengths. Each control has a supported GPUI
WindowControlArea; the backend supplies HTMINBUTTON/HTMAXBUTTON/HTCLOSE/HTCAPTION.
Mouse events keep propagating to native handlers: maximize/minimize are native
commands and close posts WM_CLOSE through the normal should-close path. Keyboard
and accessibility activation use the same native close request rather than
destroying a GPUI entity or calling app Quit. System-menu labels are read from
the owned HWND, preserving OS localization; fallback labels cover API failure.
The caption hitbox blocks underlying page controls. Fullscreen omits the strip;
the restore icon and native system-menu label follow maximize state.

Source's Ghost vector is retained exactly. The minimize/maximize/restore/close
vectors and46-design-point control widths implement conventional Windows caption
geometry; they still require comparison with actual Electron/GPUI Windows frames.
Do not treat Linux visual fixtures as proof of Windows snapping, OS themes,
nonclient accessibility, drag, native hit tests or busy-close behavior. Existing
Windows/macOS tray/Quick lifecycle gaps remain independently required.

Source also enables transparent acrylic on Windows build 22000+ and sidebar
vibrancy on macOS (`desktop/main.js`48–52). The current opaque caption covers the
non-glass path. Those native materials and transparent caption/background
composition remain required; the Linux fixture is not evidence of Windows 11 glass.

`smoke-caption-renderer.py` captures the real caption renderer in an isolated
example under private Xvfb/lavapipe.12 frames cover80/100/125/200% across dark,
light and Basalt. Pixel checks require exact background/height and all3 visible
button glyphs; an initial capture exposed GPUI SVG's explicit-tint requirement,
which is corrected. This is layout evidence only. Every frame is unaltered.

`native_caption_keyboard_close_preserves_the_owned_window_message_path` is a
Windows-only bounded test: a hidden owned STATIC window supplies localized
system-menu labels; WM_CLOSE is posted and retrieved from only its own message
queue, then the owned HWND is destroyed. No desktop surface, renderer, input,
account or host window is used. Run it on Windows CI with:

```
cargo test --release --bin scoria native_caption_keyboard_close_preserves_the_owned_window_message_path
```
