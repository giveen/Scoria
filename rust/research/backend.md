# Backend migration research

Inspected against the Electron reference on branch `codex/gpui-port`, 2026-12-15.
This document records contracts and remaining work; it does not certify parity.

## Boundaries and native equivalents

| Electron source | Contract to preserve | Rust/native replacement and current status |
| --- | --- | --- |
| [`desktop/main.js`](../../desktop/main.js), lines 113–160 | `store/<key>.json`; grammar `^[a-z0-9-]+(/[a-z0-9-]+)?$`; missing reads return null; corrupt JSON fails; serialized atomic replace writes; chat removal also forgets pictures | `app/src/store.rs`: compatible JSON reads/writes/removes, unique atomic temporary files, clone-shared write lock; picture cleanup still requires the media service |
| [`desktop/keys.js`](../../desktop/keys.js) | `store/auth/keys.bin`; Electron `safeStorage` ciphertext, or owner-only plaintext when OS encryption is unavailable; updates affect memory only after persistence | `providers::credential_get/set`: OS credential store, no plaintext fallback; **not** a decoder for the old Electron ciphertext; safe migration remains required |
| [`desktop/chatgpt.js`](../../desktop/chatgpt.js) | Browser OAuth authorization with local callback, token refresh, limits, logout/cancel, encrypted auth persistence | Separate OAuth adapter still required; API-key HTTP transport explicitly rejects `chatgpt` |
| [`desktop/llm.js`](../../desktop/llm.js) | Request IDs, cancellation per request/window, `{type:content/reasoning/activity/done/error}`, `{status,code,message,aborted}` error metadata | `providers::complete` handles real text SSE, reasoning accumulation, tool-call reconstruction, usage, interruption/error detection; current callback carries text only, **not all original event types** |
| [`desktop/openai.js`](../../desktop/openai.js) | Responses API/Codex transport, native conversation objects, model effort levels/fast tiers, account limits, unsupported-parameter recovery | Current generic Chat Completions transport does not replace the original Responses/Codex adapter |
| [`desktop/anthropic.js`](../../desktop/anthropic.js) | Messages SSE, structured content, thinking signatures, tool input fragments, prompt caching, fast mode, fallback recovery, native replay | `providers.rs` supports basic Messages text/thinking/tools SSE and usage; request conversion/cache/fast/fallback parity remains open |
| [`desktop/local.js`](../../desktop/local.js) | Ollama, LM Studio, llama.cpp and compatible servers; automatic root detection, capabilities, token windows, native Ollama NDJSON, Qwen template/effort controls, fallback memory | Generic OpenAI-compatible HTTP SSE implemented; detection, Ollama NDJSON, server-specific knobs/fallbacks remain open |
| [`desktop/openrouter.js`](../../desktop/openrouter.js), [`desktop/opencode.js`](../../desktop/opencode.js) | Provider catalogs, prices, contexts, capabilities, account balances, streaming/native formats | Generic compatible API calls are available; all catalog/account/capability semantics need dedicated parity coverage |
| [`desktop/copilot.js`](../../desktop/copilot.js) | Official CLI JSON-RPC harness, session reuse, authentication, side models, host tool handlers, abort/disconnect | Native process + JSON-RPC adapter required; HTTP path rejects `copilot` |
| [`desktop/antigravity.js`](../../desktop/antigravity.js) | `agy acp` stdio Agent Client Protocol; auth methods, persistent sessions, model catalog, file/media/tool events, enabled MCP session configs | Native process + ACP adapter required; HTTP path rejects `antigravity` |
| [`desktop/basalt.js`](../../desktop/basalt.js) | Executable/config discovery, process launch/log/stop, health/metrics polling, model load/unload, VRAM reserve, tokenization | `std::process` + HTTP service manager required; generic text completion alone does not implement engine management |
| [`desktop/mcp.js`](../../desktop/mcp.js) | stdio, Streamable HTTP, legacy SSE/auto fallback, cancellation; tools/resources/templates/prompts; discovery; roots; live capabilities; stable names | Official Rust `rmcp` SDK is suitable for stdio and Streamable HTTP clients; verify legacy SSE support separately; no completed MCP manager yet |
| [`desktop/tools.js`](../../desktop/tools.js) | Shell/file/git/web/media/browser dispatch, scope/privacy restrictions, cancellable jobs, output truncation, environment, project guide, filesystem marks/changes, ports | `app/src/tools.rs`: read/write/edit/list only, strict workspace scope, explicit write approval, private-root denial, symlink checks; other tools remain unavailable |
| [`src/agent/agent-tools.js`](../../src/agent/agent-tools.js) | ASK/AUTO/FULL policy, saved per-chat grants, shell/git command analysis, browser site boundaries, user file attachment exceptions | Policy engine port required; the current `allow_write` parameter is a primitive, not equivalent to all original permission modes |
| [`desktop/browser.js`](../../desktop/browser.js) | Embedded Chromium tabs, shared browsing profile, CDP, DOM/accessibility refs, nested frames, click/type/select/keyboard/scroll, screenshot/pictures, uploads/downloads, takeover | GPUI supplies native drawing, not a browser engine; choose an embedded web engine or managed Chromium backend and test view embedding separately; an external link is not parity |
| [`desktop/pictures.js`](../../desktop/pictures.js), [`desktop/media.js`](../../desktop/media.js) | Chat-private media, `ogpic:` serving, decoded dimensions, safe remote fetch, AES-GCM sealed images, copy/reseal/delete, video frame extraction | Image decoding/rendering and encrypted cache plus media process integration required |
| [`desktop/pdf.js`](../../desktop/pdf.js), [`desktop/images.js`](../../desktop/images.js) | PDF text/pages, rendered PDF export, OpenAI image generation/reference images, saved files | Dedicated text extraction/rendering and image-generation adapter required; GPUI screenshots do not replace PDF export |
| [`desktop/calendar.js`](../../desktop/calendar.js), [`src/calendar/`](../../src/calendar) | Event CRUD/restore, tags, feed subscriptions/import/refresh, ICS recurrence/time zones, reminders/snooze, native notifications | `chrono` can represent timestamps, but recurrence/ICS semantics need their own implementation and existing fixtures |
| [`desktop/routines.js`](../../desktop/routines.js), [`desktop/awake.js`](../../desktop/awake.js) | Persisted schedules, next-run calculation, exactly-once dispatch while app/tray runs, manual runs, forget-chat, system sleep inhibition | Native timer/service and platform inhibition APIs required |
| [`desktop/rules.js`](../../desktop/rules.js) | `~/Scoria/rules.json`, `rules.log`, project rules/trust hashes, Claude hook import, command/HTTP hooks, cancellation, journal/watch | Native rule parser/process/HTTP executor, file watcher, trust persistence required |
| [`desktop/skills.js`](../../desktop/skills.js) | User/project skill discovery, frontmatter, script lists, fetch/preview/stage/install/discard; GitHub and ZIP imports with safe paths | Native filesystem + HTTP + archive parser with equivalent staging/path validation required |
| [`desktop/quick.js`](../../desktop/quick.js) | Tray/global-shortcut quick chat, show/hide/drag/resize, transfer/claim ownership, photo windows, cross-window messages | GPUI multiwindow + native tray/global-shortcut integration required; ownership is shared app state, not copied chat state |
| [`desktop/notify.js`](../../desktop/notify.js) | Native completion notices, sound policy, focus/seen behavior, click-to-open-chat | GPUI/platform notification integration required |
| [`desktop/update.js`](../../desktop/update.js) | Version/release state, download validation, progress and safe install per target | Native update/packaging service required; About version text alone is not an updater |
| [`desktop/web-server.js`](../../desktop/web-server.js), [`desktop/web-bridge.js`](../../desktop/web-bridge.js) | Opt-in persisted LAN server on port 8000; exact browser app UI; WebSocket IPC/event bridge; bytes encoding; uploads | Keep protocol-compatible native HTTP/WS backend and browser frontend, or implement GPUI web target; a desktop-only port does not preserve LAN access |

## Storage compatibility details

The existing JSON store can be read directly from the Electron profile's `store` directory.
Do not put native state in a new empty directory and call existing chats migrated.
`Store::new` takes that **store directory**, not the profile directory.

The library index is `index.json`; it holds `folders`, `chats`, and `home.collapsed`.
Each chat record may contain arbitrary evolving fields; preserve unknown keys on round trips.
Each `chats/<id>.json` contains messages, token/usage state, and related state.
Projectless chats use `~/Scoria/Chats/<space>` as their working folder; project chats use
their selected project folder. The original migrates `~/OpenGhost/Chats` and rules files
to `~/Scoria` and rewrites index paths. See [`src/ui/library.js`](../../src/ui/library.js),
lines 58–130, and [`desktop/main.js`](../../desktop/main.js), lines 28–35.

Many preferences are in Chromium `localStorage`, **not** `store/*.json`:
`openghost.mode/model/catalog`, `deepseek.effort`, provider hand-entered models/context,
`openghost.lang`, themes/look/width/transparency, notification and composer settings.
A native JSON preferences file alone does not import these. Preserve the original profile;
provide an explicit export/import path rather than reading LevelDB files while Electron runs.

API keys are stored through Electron `safeStorage` in `keys.bin`. Rust keyring stores
new credentials under service `com.scoria.app`, username `native-api-key/<provider>`.
There is no claim of binary interoperability between those formats. `credential_get` returns
`None` only for a genuinely missing entry; an unavailable/locked OS credential store returns
an error. `credential_set(provider, "")` explicitly deletes an entry. Credentials are not
written to JSON or included in `ProviderConfig`'s Debug output.

Password-protected chat format is particularly strict:

- Password normalized to NFC, then UTF-8.
- Random 16-byte salt, encoded standard base64.
- PBKDF2-HMAC-SHA256 with 600,000 iterations; 256-bit AES key.
- AES-256-GCM with random 12-byte nonce; base64 `{iv,data}`, where data includes GCM tag.
- Password and derived keys remain memory-only; locked title/message/picture content stays sealed.
- Source: [`src/chat/chat-lock.js`](../../src/chat/chat-lock.js); image envelope is separate in [`desktop/pictures.js`](../../desktop/pictures.js).

## HTTP/SSE implementation evidence and limits

`app/tests/backend.rs` uses real loopback HTTP servers, not hard-coded provider outputs.
It checks Unicode content deltas, fragmented tool arguments, system messages, Anthropic
paragraph boundaries/thinking/usage, truncated streams, HTTP failures, length-limited tool
suppression, cancellation before request start, and refusal to impersonate account adapters.
It also checks JSON storage grammar/atomic format/concurrent clones/corruption and scoped
filesystem operations with BOM/CRLF and symlink escapes.

Blocking HTTP cancellation is currently checked between reads. A provider that stalls a
socket can hold that worker until the 300-second HTTP timeout. This is not parity with the
original AbortController and must be fixed before claiming responsive cancellation.
`complete` currently exposes text-only incremental callbacks; reasoning/tool activity are
returned at completion. Request-level effort, tools/schema, max tokens, vision conversion,
native conversation replay and every recovery path still need a richer request/event type.

The file tools intentionally reject every path outside the selected workspace. That is a
safe primitive and a documented behavior difference: the original permission engine may
approve additional user-requested external locations. Shell/process execution remains
unavailable rather than pretending that canonicalizing one path sandboxes a shell.

## Primary dependency references

- [reqwest crate documentation](https://docs.rs/reqwest/0.12.28/reqwest/): blocking/async clients, TLS, JSON and redirect policy; implementation pins the 0.12 line in Cargo.lock.
- [Keyring 4.2.0 Entry](https://docs.rs/keyring/4.2.0/keyring/v1/struct.Entry.html) and [v1 source](https://docs.rs/keyring/4.2.0/src/keyring/v1.rs.html): native macOS Keychain/Windows Credential Manager/*nix Secret Service, errors distinct from missing entries.
- [Official Rust MCP SDK](https://docs.rs/rmcp/latest/rmcp/): client features, child-process transport, Streamable HTTP; legacy transport compatibility remains to be verified.
- [RustCrypto AES-GCM](https://docs.rs/aes-gcm/latest/aes_gcm/): authenticated AES-GCM primitive; matching Electron's envelope also requires PBKDF2/base64/NFC and fixture verification.

No `scrt4.md` was found in the repository, `~/.codex`, or `~/.agents` in the instruction search.
