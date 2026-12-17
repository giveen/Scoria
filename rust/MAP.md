# Migration map

Goal: replace Scoria's Electron desktop application with GPUI, preserving all screens and behavior.

Decision index: [DECISIONS.md](DECISIONS.md). Original source remains reference and fallback during development.

| Unit | State | Evidence / owner |
| --- | --- | --- |
| Original UI capture and control inventory | reference captured | 68 actual Electron windows, settings schema and seven dictionaries; `visual/baseline/` |
| GPUI API and native input | implemented in part | `input.rs`: Unicode/IME, selection/wrapping/clipboard/history; physical editing and restart checks |
| Feature / integration inventory | recorded | `research/feature-inventory.md`; unchecked items still require implementation and evidence |
| JSON store and pane merging | implemented and tested | Atomic compatible JSON, symlink checks, chat-index and preference field merges, temporary chat exclusion |
| Provider transport | implemented in part | Native OpenAI Responses/catalogue and Anthropic thinking/Fast/native blocks; compatible Chat Completions; ChatGPT PKCE/keyring/refresh and isolated OAuth tests; Copilot CLI account/catalogue, retained tool-reply protocol, scoped approvals, summary isolation and owned-child cleanup with nineteen focused tests/eighteen physical checks; real account/billing validation, shared warm CLI process, Antigravity ACP and balances remain open |
| Scoped native tools and agent loop | implemented in part | File/MCP calls, checkpoints, cancellation and explicit effect approval; physical approved-write check; automatic in-loop summaries preserve completed tools and resume requests; full harness remains open |
| Native application shell / sidebar / chat | implemented in part | GPUI renders directly; many original navigation/edit/export/multi-model interactions still open |
| Split panes | implemented in part | Concurrent turns, separate histories/drafts, hidden-pane retention, divider resize and existing-chat focus; physical split checks; paired sidebar/multi-chat/scroll parity open |
| All settings and provider screens | implemented in part | Ten tab routes and provider details; persisted values do not prove every control has operational behavior |
| General standing instructions and files | implemented in part | Original context metadata/payloads, UTF16 limits, cached text/images, replacement/removal, image thumbnails, source prompt/size/token differential checks and request-only image injection; nine real picker/drop/restart/request/removal checks; full previews, unusual media and external selected-file tool access open |
| Embedded browser / CDP / file transfer | implemented in part | Sandboxed owned Chrome, per-chat tabs, DOM/input/capture/transfers; native address/viewport controls and physical typing/click checks; dialogs/takeover/auth/transfer UI/IME parity open |
| MCP transports / tools / OAuth | implemented in part | Official stdio and Streamable HTTP, trust/discovery/resources/prompts/roots/logs/cancellation; protocol tests; OAuth/legacy SSE/full settings parity open |
| Calendar | implemented in part | Compatible recurrence/ICS/zones; day/week/month/tasks editor; physical CRUD/import/cancel and recurrence/custom-zone preservation checks; reminders/feeds/UI parity open |
| Basalt | implemented in part | Owned-child discovery/config/launch/log/stop/status/metrics/models/tokenizer and provider panel; mock engine tests; real model workflows still open |
| Attachments | implemented in part | Bounded text/image/Office/PDF/video/audio readers; native picker/drop/composer and provider-history integration; converter/security tests; full gallery/preview/clipboard/sealed-media UI open |
| Protected chats and notes | implemented in part | Original PBKDF2/AES-GCM, creation/lock/unlock/removal, all seven side stores and OGPS1 media resealing; WebCrypto/physical/restart checks; anchored Notes shelf, safe rich pages/checklists, selection formatting, paragraph styles and protected edits; four actual GPUI IME/geometry tests, seven edit-model tests with eight original browser cases and twenty-one physical editing checks; hidden/busy split privacy, original paste/toolbar/layout and full sealed-media UI open |
| Localization | implemented in part | Seven dictionaries/fallback/interpolation/plurals, native selector/persistence; full hardcoded-label translation and preference migration open |
| Appearance | implemented in part | Theme/look/bubble/ground selection; cached chat pictures with centered thumbnails, 2560px fitting, per-theme selections, native picker/drop/rendering and persistence/removal; lossless WebP differs from source lossy encoding; scaling/orientation/artwork/glass/animations, complete keyboard behavior and exact layout open |
| Markdown / diagrams / media / export | implemented in part | Inline styles, safe links, nested/task lists, quotes/callouts, tables, syntax colors, heading tones and exact code copy; message Markdown and active-chat Markdown/HTML/PDF exports with original transcript differentials, thirteen physical checks and byte-identical Markdown/HTML plus identical tested PDF raster; inactive-chat export, file filters, math/diagrams/interactive blocks/media and selection parity open |
| Skills | implemented in part | Project/global discovery, frontmatter compatibility, reviewed GitHub installation, managed update rollback, explicit mentions and read-only agent resource tools; physical installation/use checks; chat-card and full tool/UI parity open |
| Routines | implemented in part | Original recurrence differential tests, durable claims, native editor/list and scoped agent dispatch; Linux sleep/lid inhibitor with private-D-Bus FD lifecycle/eight physical checks; Windows detached restoration watchdog and macOS caffeinate/authorized lid watchdog with original script differential and owned-process tests; actual platform power/lid behavior, model selection and complete localization/UI remain open |
| Economy / compaction | implemented in part | Source differential budget/Ghost Max/estimate/retained-turn checks, original-format settings, native control, bounded multipart summaries with exact-data retry, preserved saved transcripts and wire history, manual/pre-send/in-tool-loop automatic compaction; five in-loop regressions and nine physical success/failure checks; model-switch recovery, hooks, full price discovery, Ghost Max record integration and animated arc parity open |
| Notifications | implemented in part | Original notify.json, source differential plain text/limits/sound/unread policy and protected redaction; native Linux delivery/actions, launcher badge protocol, original MP3 sound process and Listen control; thirteen physical background/visible/approval/settings/restart checks against isolated desktop fixtures; animated toast/taskbar badge and inert disabled controls with three physical frame/settings checks; actual desktop/audio validation, Windows/macOS, mini/quick-chat integration, speaker animation and complete preview styling remain open |
| Quick chat | implemented in part | Native Linux tray and X11 root retention; real Quick peer/composer, source quick.json, global key grab, checked idle handoff, retained busy New, attachments and correct cross-window notifications; twelve physical checks plus original config and private-Xvfb hotkey tests; geometry/freshness/photo/shortcut recording, busy-main expansion and Wayland/Windows/macOS integration remain open |
| Remote web access | open | Original network authentication and protocols required |
| Packaging / CI / release / updates | build workflow added | Linux tests and native Windows/macOS release-build jobs/artifacts; local Windows GNU all-target compile checks; actual platform runtime/packaging/update and real power behavior remain unverified; X11 tray/shortcut/Quick workflows tested in isolated fixtures |
| Complete functional and visual parity | open | Not complete until every feature is verified |

No features have been waived. No behavior differences have been approved. No obligations have been attested or bound by hand.

Run instructions and verification commands: [README.md](README.md). Functional reports record
their exact binary hashes. [The comparison gallery](visual/comparison/index.html) and
[visual findings](visual/native/state-smoke/visual-review.md) record gaps; a captured screen
does not establish functional or visual parity.
