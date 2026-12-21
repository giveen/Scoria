# Native remote web access

The native port now serves the original browser frontend over the Source-compatible LAN
HTTP/WebSocket protocol ([`desktop/web-server.js`](../../desktop/web-server.js),
[`desktop/web-bridge.js`](../../desktop/web-bridge.js)). The desktop itself stays GPUI;
remote access is an opt-in service in General settings, persisted as
`web-access.json` (`{"enabled": bool, "port": u16}`; default port 8000, env override
`SCORIA_WEB_PORT`).

## Implemented

- `app/src/web_server.rs`: static serving from `SCORIA_WEB_ROOT`, repo root or packaged
  `web/` assets; path traversal, symlink and main-code refusal; MIME types; WebSocket
  upgrade with Origin/Host and key validation, explicit 403 rejection, heartbeat and
  stale-client close; uploads under the profile's `web-uploads` directory; the Source
  channel tables (`CHANNELS`, `SENDS`, `SUBS`) and stored-profile bridge core.
- `app/src/ui/web_panel.rs`: General settings switch, address/error text and service
  lifecycle (`start_if_enabled`, `stop` on drop).
- `app/src/web_channels.rs`: native handlers registered on the bridge with Source
  argument order, result shapes and event names:
  `store:*`, `keys:write`, `web:upload`, `quick:get/set`, `notify:get/set`,
  `awake:get/set`, `routines:list/add/update/remove/forget`,
  `calendar:get/add/update/remove/restore/tags/snooze/feed/feed-update/feed-remove/feed-refresh`,
  and `skills:list/read/prepare/commit/discard`. Calendar feeds fetch bounded iCalendar
  over HTTP(S), keep Source's `calendar-feeds` cache, attach entries to `calendar:get`
  and `calendar:changed` while enabled, support copy-into-calendar, refresh and removal,
  and restore entries under their original id. Feed add/refresh reuses the Calendar
  module's bounded fetcher and feed methods, so redirect/error rules match the app path.
  Mutations broadcast Source-shaped
  `routines:changed`, `calendar:changed` and `skills:changed` events.
- `app/src/web_channels/extra.rs`: native data channels for Rules and provider state.
  Rules use the same profile-owned `RulesStore` as the app (`rules:read`, `rules:write`,
  `rules:project`, `rules:write-project`, `rules:trust`, `rules:claude`, `rules:log`,
  `rules:journal`, `rules:file`) and emit `rules:changed` after writes; `rules:run` and
  `rules:cancel` return a structured error because live hooks belong to the app Rules
  runtime. Provider channels expose `llm:models`, `llm:account`, `llm:speed` (OpenRouter
  endpoint check), `llm:steps` (cached `model-prices.json` with bounded OpenRouter refresh),
  `auth:status/cancel/logout/limits` using the profile-scoped ChatGPT account, and
  `copilot:status/disconnect`, `antigravity:status/login/disconnect`. `llm:image`,
  `auth:login`, `routines:now` and `calendar:import` return explicit structured
  unavailable responses because they require the app window or native picker. Pure
  `mcp:parse-json` import parsing is also bridged. `routines:now` reports `none` for an
  unknown routine before returning unavailable.
- `scripts/package-native.py` bundles the browser assets under `web/` in native
  archives, with the packaged manifest `web_root` entry.

## Evidence

- `app/tests/web_server.rs`: 5 loopback tests for static security, WebSocket
  protocol/events/upload/persistence, source table parity, lifecycle and failure.
- `app/tests/web_channels.rs`: 5 passing loopback WebSocket tests for role/event gating,
  data-channel CRUD/events/persistence, calendar restore and loopback feed
  subscribe/copy/refresh/remove, Rules store/project/trust/log/Claude-import channels,
  cached price steps, and loopback model catalogue plus structured unavailable paths.
  The focused `web_server` suite also passed 5/5.
- `scripts/smoke-native-web.py`: 25 physical checks on the built binary (switch on/off,
  HTTP/shim, WebSocket Origin rejection, store read/write/remove, upload, status,
  restart restore, close stops server, notify/quick/awake, routines CRUD, calendar
  add/remove/restore, invalid-input errors, profile Rules write/read/journal, cached
  `llm:steps`, and loopback iCalendar feed subscribe/refresh/remove); report in
  `visual/native/web-smoke/report.json`. The final run passed 25/25 with no error on
  binary SHA-256 `8a401236eef6a9bb44326010013ecba3d6ef1013967b81aa1ee7297533f6d8ba`.
- `scripts/test-package-native.py` (18 tests) and the packaged-binary check in
  `scripts/smoke-native-package.py` verify bundled `web/` assets are served.

## Remaining gaps

- Live app-window channels are still not bridged: `llm:start`/`llm:abort` streaming,
  `browser:*`, live `mcp:*` manager operations beyond `mcp:parse-json`, `basalt:*`,
  `tool:*`, `proof:*`, `pictures:*`, file/folder/path dialogs and saves, `edit:do`,
  `lang:*`, `theme:set`, `size:*`, `update:*`, `access:*`, `quick:*` window sends, and
  `calendar:import`/`routines:now`/`rules:run` live execution. Those requests receive
  structured unavailable responses or explicit "No handler for {channel}" errors.
- Calendar feed import is bounded to 8 MiB / 25 s and uses the native ICS parser;
  custom VTIMEZONE entries in a remote feed are converted to local wall times in the
  feed cache, unlike Source's in-page zone objects.
- Rules `rules:changed` is emitted by bridge writes; external edits to `rules.json`
  are not watched by the web server process.
- Source accepts a `file:` frame URL in `fromApp`, so the native server exposes its
  registered data channels without adding a login layer (consistent with Source's own
  warning); this is not a new security boundary.
- No real external browser chat session has been verified end-to-end against the served
  Electron frontend in this workspace.
