# MCP server cards, discovery and settings switches

Reference: `src/settings/settings-mcp.js`, `src/styles/settings-mcp.css`, `desktop/mcp.js` and
the shared manager in `desktop/mcp-shared.js`. Original Source frames are in
`visual/mcp-card-original/`; the paired gallery is `visual/mcp-card-comparison/index.html`.

## Implemented

- Native server cards render the original captions: command/address, active or configured
  transport, server version, tool/resource/prompt counts and the enabled/total tool caption.
  Secrets stay in the retained configuration and never reach card captions
  (`mcp::settings::card`).
- Expanded cards show the live tool catalogue with Source read-only/destructive badges.
  Tools can be switched off/on individually; the switch persists `disabledTools` through the
  manager actor without reconnecting (`Manager::set_tool_enabled`).
- A server-level switch toggles `enabled`, stops the owned process when disabled and never
  grants trust or changes identity/transport fields (`Manager::set_enabled`).
- Resource, Template and Prompt tabs keep duplicate display names apart by URI/identity;
  resource Preview reads the selected resource from the live owned peer.
- Explicit Discover reads the six original configuration locations under the profile home,
  with a 1 MiB bound, cancellation and stale-epoch guards (`mcp::settings::discover`). Adding
  a discovered entry persists an inert, untrusted configuration; it does not launch a process.
- SDK initialization failures use the original `MCP error <code>: <message>` wording
  (`mcp::settings::failure_text`) without exposing raw error data.
- Tab order, focus shadows and Space release activation follow the Source controls; holding
  Space does not prematurely toggle a focused switch.

## Evidence

- `cargo test --test mcp_settings`: 3 source-differential cases for card captions, discovery
  order/aliases and SDK error text.
- `cargo test --test mcp::manager::tests`: 11 manager cases; the new
  `settings_switches_preserve_trust_and_identity_and_update_tool_admission` exercises both
  switches through the owned stdio fixture.
- `python3 rust/scripts/smoke-native-mcp-cards.py`: 21 independent physical checks on an
  isolated profile and owned stdio peer (cards, tools, badges, switches by pointer and
  keyboard, tabs, preview, discovery Add, disable reaping, error/connect/disabled states).
- `python3 rust/scripts/compare-mcp-cards.py`: eight raw 1280×840 Source/native pairs and
  exact input/binary hashes in `visual/mcp-card-comparison/manifest.json`.

## Remaining gaps

- The generic Add/Edit/Import form still needs its own full visual comparison; its functional
  checks remain in `smoke-native-mcp-settings.py`.
- Switch spring/background transitions and button press scaling are not ported.
- Shared glass/backdrop rendering, surrounding sidebar state and font rasterization are
  outside this panel comparison.
- Native explicit trust is retained: discovery Add saves an inert, untrusted configuration,
  while Source adds enabled configurations immediately. This is an intentional safety
  difference, not full parity.
- OS reduced-motion synchronization, live in-turn catalogue replacement and full remote
  authentication behavior remain separate work.
