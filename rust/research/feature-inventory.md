# Scoria parity inventory

The Electron source remains the behavior reference. Every unchecked item requires native
implementation and functional evidence; screenshots alone cannot close it. This inventory
was derived from the actual preload API, app UI modules, main-process handlers and tests,
not solely from the README. Status is conservative and should be updated only with evidence.

## Main views and navigation

- [ ] Startup splash, welcome tour, onboarding/provider prompt, version changes.
- [ ] Sidebar folder/home groups, collapse, rename/order, new chat, temporary chat, unread/activity.
- [ ] Search/spotlight with keyboard navigation; preview and selection/context menus.
- [ ] Chat switch, create/rename/delete/archive/restore/fork, message edit/copy/retry/export.
- [ ] Composer multiline entry, caret/selection, clipboard, drag/drop, attachment picker/previews.
- [ ] Model picker including multi-model selection, provider groups/capabilities, custom models.
- [ ] Effort picker, economy mode, fast tier, mode picker ASK/AUTO/FULL and persistent per-chat defaults.
- [ ] Chat/agent workspace modes, browser/notes/routines/calendar panels and panel resizing.
- [ ] Split views and paired chats, isolated composers/browser state, drag resize, scroll/selection.
- [ ] Side/mini/multi chats, compare/fuse model results, shared settings without state leakage.
- [ ] Quick chat window/tray/global shortcut, ownership handoff to main window, photo window.
- [ ] Message dates, folding, virtualization, scroll anchors, smooth auto-follow and bottom button.
- [ ] Markdown/code/highlight/LaTeX/diagrams/charts/tables/widgets/pitch and interactive blocks.
- [ ] Source links/citations, files/folders, media gallery/sliders, video, image lightbox/save.
- [ ] Password protect/unlock/relock/remove password; sealed titles/messages/media.
- [ ] Context meter, token accounting, compact/summarize, model-switch recovery and history continuity.
- [ ] Accessibility roles/names, keyboard shortcuts, focus and screen-reader announcements.
- [ ] Basalt/dark/light/system themes, look, glass, backgrounds, transparency, width, scaling/reduced motion.
- [ ] All shipped UI languages: English, French, Italian, Portuguese, Russian, Ukrainian, Chinese.

Sources: [`index.html`](../../index.html), [`src/ui/`](../../src/ui),
[`src/chat/`](../../src/chat), [`src/blocks/`](../../src/blocks), [`src/core/`](../../src/core).

## Settings: ten main tabs and their subviews

The reference has **ten** top-level settings tabs at `index.html:123–190`.
Provider detail pages are additional subviews; all must be captured and exercised.

| Tab | Native parity obligations | Source |
| --- | --- | --- |
| General | chat/agent mode defaults, compact settings, user context, quick-chat options, sleep inhibition, web access, files/privacy/data actions | [`settings-general.js`](../../src/settings/settings-general.js) |
| Composer | sending key/Enter policy and composer behavior | [`settings-composer.js`](../../src/settings/settings-composer.js) |
| Notifications | completion notification policy/sound, native interaction and preview | [`settings-notify.js`](../../src/settings/settings-notify.js), [`desktop/notify.js`](../../desktop/notify.js) |
| Memory | memory list/add/edit/remove/forget and persistent agent memory behavior | [`settings-memory.js`](../../src/settings/settings-memory.js), [`memory.js`](../../src/settings/memory.js) |
| Rules | user/project rules, trust, hook import, add/edit/reorder/toggle/remove, journal and file reveal | [`settings-rules.js`](../../src/settings/settings-rules.js), [`rules.js`](../../src/settings/rules.js) |
| Providers | service grid and all account/key/configuration/detail screens listed below | [`settings.js`](../../src/settings/settings.js) |
| MCP | servers list/import/discovery/add/edit/remove; stdio/HTTP/SSE fields; connection/errors/log; tools toggle, resources/templates/prompts | [`settings-mcp.js`](../../src/settings/settings-mcp.js) |
| Usage | account balances/limits, chat totals and provider/model usage, formatting/reset/detail | [`settings-usage.js`](../../src/settings/settings-usage.js), [`src/ui/usage.js`](../../src/ui/usage.js) |
| Appearance | four themes, look choices, custom picture, UI scale/auto, chat width and transparency controls | [`settings-appearance.js`](../../src/settings/settings-appearance.js) |
| About | app/version/platform, release/update state, project/source links, language control where shown | [`settings-about.js`](../../src/settings/settings-about.js), [`settings-language.js`](../../src/settings/settings-language.js) |

Required provider subviews (sources ordered exactly as `settings.js:7`):

- [ ] ChatGPT browser sign-in, cancel, connected account, limits, sign-out.
- [ ] OpenAI API key, model list/manual names, service tiers/account usage.
- [ ] Anthropic key, model list/manual names, thinking/fast metadata/account usage.
- [ ] DeepSeek key/balance, models, direct streaming and retries.
- [ ] OpenRouter key/account credits/limits/catalog/context/pricing.
- [ ] OpenCode Go key/models/account.
- [ ] OpenCode key/models/account.
- [ ] GitHub Copilot CLI discovery/path/token/connection/models/limits/disconnect.
- [ ] Antigravity CLI path/discovery, four authentication methods, models/disconnect.
- [ ] Basalt address/context/models plus binary directory/config discovery, launch/log/stop,
      engine status, metrics, active model load/unload, VRAM reserve and tokenizer.
- [ ] Local server presets (Ollama/LM Studio), detection, context/manual model names.
- [ ] Custom compatible service address/key/context/manual models.

## Agent/runtime and security behavior

- [ ] Normal streaming replies, incremental reasoning/activity/tool events and final native blocks.
- [ ] Exact provider error metadata/status/code, auth/configuration remedies, visible retry actions.
- [ ] Cancellation of HTTP streams, CLI sessions, queued/running tools and pending approvals.
- [ ] Automatic retry/resume for transient disconnect/overload without replaying completed writes.
- [ ] Interjections/queued messages/send-now, concurrent helper/agent lanes and ownership.
- [ ] Plan create/update/check/proof/finish, fact keeper, predictions and summaries.
- [ ] Tool-schema conversion for every provider and model tools/vision/effort capability negotiation.
- [ ] ASK/AUTO/FULL permissions, per-chat saved grants/reset, read-only/risky shell/git analysis.
- [ ] Privacy boundaries: profile/keys/cookies never available to model file/browser tools.
- [ ] Projectless chat folder isolation, project guide loading, path/symlink protection.
- [ ] Multi-agent file queue/coordination, git marks/changed files, ports/conflict avoidance.
- [ ] Rules hooks at all original lifecycle points; project rules require matching trust.
- [ ] MCP enabled tools, resources and prompts in agent/harness sessions; calls cancel safely.
- [ ] Skills list/read/stage/install/discard, safe GitHub/ZIP importing, explicit skill choice.
- [ ] Memory/user context/pictures in prompts; persistent/private notes and routines context.
- [ ] Calendar agent tools, event parsing, reminders, ICS import/feeds/recurrence/time zones.

## Native/backend service contracts

- [x] Existing JSON store key validation, missing/corrupt reads, atomic write/remove primitives.
- [x] Basic OpenAI-compatible and Anthropic HTTP/SSE completion transport with real loopback tests.
- [x] Scoped read/list/write/edit primitives with approval, BOM/CRLF and symlink tests.
- [ ] Complete provider API parity (see [backend research](backend.md) for the explicit gaps).
- [ ] Safe migration of Electron localStorage preferences and `safeStorage` credentials.
- [ ] Compatible password-protected chat/media encryption and cross-window write merging.
- [ ] Shell/git/fetch/web search/image search/video/PDF/image-generation/browser tool implementations.
- [ ] Native reveal/open/copy path/terminal, folder and save dialogs, default chat-folder cleanup.
- [ ] Embedded browser tab control, screenshots/live frames, auth sessions, file transfers/takeover.
- [ ] Native clipboard/edit menu, titlebar/window size/theme/language, restart/full disk access UI.
- [ ] Native tray, notifications/sound, shortcut registrations and sleep inhibitor.
- [ ] Routine/calendar background scheduling and click-to-open notification routing.
- [ ] Native updater and Windows/macOS/Linux packaging/icons/app identities.
- [ ] Opt-in LAN web UI/WS backend, upload/download, connection-origin isolation.

## Existing regression evidence to retain and translate

The current `package.json` test commands include policy, provider, calendar and layout
regressions. They are source-specific JavaScript tests and therefore do not prove the native
port simply by remaining green. Equivalent native cases must exercise the new owner:

- Provider: `openai-effort-errors`, `model-window`, `model-fast`, `gpt-ultra`, `basalt-provider`,
  `opencode`, `copilot`, `antigravity`, `credits-accounts`, `chat-effort`, `overload-retry`.
- Security/storage: `approval-permissions`, `rules`, `agents-queue`, `chat-eviction`,
  `post152-storage-ui`, `post152-ownership-ui`, `browser-file-transfer`, `web-access`.
- Runtime: `auto-resume-transient`, `compact-model-recovery`, `compact-record-retry`,
  `agent-plan`, `plan-proof`, `fact-keeper`, `chat-multi-model`, `consumer-chat`.
- Calendar: `calendar`, `calendar-ics-check`, `calendar-words-check`, `calendar-keeper`.
- UI: `native-visuals-ui`, `composer-photo-preview-ui`, `app-controls-ui`, `split-isolation-ui`,
  `split-view`, `split-sidebar-scroll-ui`, `split-interactions-ui`, `message-dates-ui`,
  `sidebar-scrollbar-ui`, `mcp-ui`, `basalt-theme`, `lock-card-motion`, `plan-island-motion`.

## Screenshot comparison protocol

- Capture the actual Electron app in a disposable profile at a fixed viewport and scale.
- Capture native GPUI at the same viewport/scale using the same deterministic fixture data.
- Include empty/chat/agent/streaming/error/locked/multimodel/split/quick/browser/calendar/media
  states; ten settings tabs; twelve provider sources' detail/connected/error states.
- Include light/dark/Basalt and narrow/scaled/keyboard-focus/reduced-motion states.
- Compare layout, text, colors/icons, clipping/scroll, hover/focus and modal stacking; inspect
  screenshots visually and keep explicit diff findings, not only automated image metrics.
- Exercise each displayed control and persistence/restart behavior. A static mockup is not
  functional parity, and a screenshot with a control is not evidence that it works.
