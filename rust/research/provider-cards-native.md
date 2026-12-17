# Ordinary provider cards and native catalogue discovery

This unit ports the actual `Settings` cards for Anthropic, DeepSeek, OpenRouter,
local and custom services. It reuses the existing native Anthropic adapter and
credential store. API keys remain concealed until the eye is activated, and
key writes run off the UI thread. Debounced requests are cancelled and guarded
by credential, configuration and shared catalogue generations. Address/model
edits retain unknown saved configuration fields and active per-chat choices.
Malformed handwritten-settings files are preserved with a visible error.

Local/custom discovery implements the original address/base rules, Ollama,
LM Studio and llama.cpp capability metadata, manual model names and context
limits. The catalogue shares the served transport's ten-minute capability
refusal cache. Successful capability retries notify the owned UI turn, which
refreshes discovery without modifying another provider's current inputs.
Native legacy handwritten model rows survive refreshes when the server omits
them. Explicit legacy Anthropic profile routes retain their native adapter.

`tests/provider_card.rs`, `provider_catalog.rs` and `served_catalog.rs` contain
12 tests. Their Node fixtures execute original functions and DOM construction
from `src/settings/settings.js`, `desktop/local.js` and the vendor modules, rather
than an independently rewritten JavaScript oracle. They cover card fields,
presets, translated error classification, minimum-window blur warnings,
capability conversions, refusal states, actual owned HTTP discovery, auth
rejection and cancellation. Bodies are bounded; oversized catalogues fail
explicitly. Owned HTTP clients disable automatic proxy routing and redirects.

`scripts/smoke-native-provider-cards.py` drives the real GPUI binary in private
Xvfb with temporary profiles, fake keys and an owned HTTP peer. Its report pins
the executed binary SHA-256. It exercises API-key reveal/keyboard conceal,
accept/reject/clear, a stalled stale rejection, handwritten models/context,
metadata and preference preservation, keyless custom auth, malformed storage,
and a real local completion whose capability refusal triggers discovery.
No vendor account, external endpoint or host inference service is contacted.

`scripts/capture-electron.cjs --ordinary-provider-screens` captures the original
renderer in an isolated profile with external requests blocked. Run
`scripts/compare-provider-cards.py` to regenerate the seven-pair gallery at
`visual/provider-cards-comparison/index.html`. Both captures use 1280×840;
loopback ports and discovery timing differ. The native static card structure,
branding, translated hints and controls are implemented; typography, spacing,
focus, scroll positions, window chrome and Source animated transitions differ.
The image differences are measurements, not pixel-parity assertions. The
larger Basalt and combined OpenAI/CLI account cards are separate units.
