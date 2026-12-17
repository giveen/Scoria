# Scoria visual baseline

The reference images come from the real `desktop/main.js` and `index.html`, not recreated components. The capture harness uses a disposable home, profile, session and workspace; it has no saved accounts and blocks external HTTP requests. It seeds one local conversation for message and toolbar examples. These screenshots characterize appearance and navigation; they do not prove that account login, model inference, agent tools or OS integrations work in the replacement.

## Reproduction

From the repository root:

```sh
xvfb-run -a -s '-screen 0 1600x1000x24' node_modules/.bin/electron rust/scripts/capture-electron.cjs --no-sandbox --force-device-scale-factor=1
```

The X server is larger than the app to leave room for native window decorations. Captured content is 1280×840 at zoom 1 and device scale 1. `SCORIA_VISUAL_OUTPUT` overrides the default `rust/visual/baseline` directory. The script uses real Electron `capturePage()` PNGs and records measured dimensions and errors in `report.json`.

Verified baseline: 68 captures, capture process exit 0, `report.errors` empty, no auxiliary `captureError` entries. General settings, empty workspace, conversation, calendar, routine and split captures were also inspected directly. Xvfb emits DBus/GTK and disabled-WebGL diagnostics; these are process diagnostics, not renderer exceptions. The UI and its CSS/SVG assets render successfully.

## Reference surface

The ten actual top-level settings tabs, in order, are General, Composer, Notifications, Memory, Rules, Providers, MCP, Usage, Appearance, About. Each has Basalt, dark and light captures. Long settings pages have an additional bottom capture. Provider detail pages cover OpenAI/ChatGPT, Anthropic, DeepSeek, OpenRouter, OpenCode Go, OpenCode Zen, GitHub Copilot, Antigravity, Basalt, local llama.cpp and custom OpenAI-compatible service.

The other captures cover the empty workspace, a conversation with heading/list/code block in three themes, model picker, notes, chat search, skill search, effort, economy, new routine, calendar, chat menu, split conversations, and temporary chat. A disconnected provider grid and empty MCP, usage, memory and rules are intentional fixture states; they are not evidence for configured or authenticated states.

## Data for the port

- `rust/visual/baseline/settings-schema.json`: ordered tabs, original text, active controls with types/default values/options, section text and measured rectangles. Controls below the current scroll position remain included.
- `rust/visual/baseline/i18n-{en,it,fr,pt,ru,uk,zh}.json`: the original seven locale dictionaries evaluated from trusted source with inert platform adapters. Missing translations retain the original English fallback behavior.
- `rust/visual/baseline/report.json`: screenshot names, captured dimensions, fixture errors, blocked requests, schemas and auxiliary screen DOM snapshots. DOM snapshots may include offscreen panels; inspect the actual PNG when judging visible content.

At the reference viewport, General settings stand at x=250, y=100, width=780, height=640. The settings nav is 180px wide and the content begins at x=454. Source sizing and styling are in `src/styles/media-settings.css:1084`, `:1208`, `:2533`; the page set is in `index.html:123`.

## Comparing native captures

Native files use the corresponding `gpui-` prefix, for example `gpui-basalt-settings-general.png` beside `electron-basalt-settings-general.png`.

```sh
python3 rust/visual/compare.py --native rust/visual/native --output rust/visual/comparison
```

The comparison generates an HTML gallery, JSON inventory and per-screen pixel differences. It records missing screenshots and mismatched dimensions explicitly. RGB differences are descriptive metrics, not a pass threshold: native font rasterization, shadows and animation frames differ, and a visually identical control can still be nonfunctional. Behavior must be verified independently.
