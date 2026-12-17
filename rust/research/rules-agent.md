# Native agent Rules hooks

This unit connects the application-owned Rules runtime to the existing native model/tool loop. `AgentContext.rules` is optional; the default path keeps existing behavior. `RuleContext::new` defaults eligibility false. UI callers supply the runtime, chat identity, language, exact turn cancel token, effort and bounded owned prompt callback, and enable it only for an eligible agent workspace. Model arguments cannot construct this context or enable effects.

## Source references

The oracle loads the unchanged original `src/chat/chat.js`, `src/chat/chat-helpers.js`, `src/settings/rules.js` and AgentTools modules in a VM. It calls the actual Chat adapters with scripted Fired snapshots, not a handwritten replacement of their logic. Effects are supplied only by owned temporary fixtures and loopback servers.

| File | SHA-256 |
| --- | --- |
| src/chat/chat.js | 44c360873e6d57686853fb34340a69ab270dc1b875fc9d2a6db43e8128cefc9f |
| src/chat/chat-helpers.js | d9901fa268c8e467a810757a45ae1c93b05017f8c61f3d35ac67784470c8722d |
| src/agent/agent-tools.js | 5f1fd85e747517051335e245853162a5300dfce8c70ff8a0645a916c4181c55b |

Relevant source methods are ruleContext/rules (2044–2065), stepFacts (2111), ruleBefore/Permission/After/Batch/Stopping/Prompt (2121–2235), useTool (2276 onward), approve (2597), StopFailure (2716) and compact (2845 onward). Exact small note strings come from RULE_NOTES in chat-helpers.js167–175; the actual methods form the differential oracle.

## Behavior

SessionStart precedes UserPromptSubmit on the first canonical user message; the saved fork origin supplies `fork` instead of `startup`. User context is appended to existing text/multimodal content, preserving images, attachments and unknown metadata. A blocking prompt stops before discovery/model requests. Root's application transport owns the corresponding canonical pending-user transformation; wire history must never be mistaken for the saved original attachment record.

`AgentEvent::RulePrompt { note, blocked }` follows the corresponding actual Rule events and precedes discovery/model/checkpoints. A successful nonempty combined note is emitted once; empty notes produce no transform event. A blocked event carries the exact returned blocked reason immediately before RuleError, so the caller removes the pending user without appending it. The public `agent::apply_rule_prompt(&mut Vec<Value>, &str, bool) -> Result<bool>` applies Source withNote/drop to the latest user only. It retains raw text, attachments, unknown fields and unrelated entries. Malformed non-text/non-array content errors before mutation. Both the agent's private compaction prefix and the UI worker's owned canonical originals receive the transform; the shared original Arc snapshot is unchanged.

PreToolUse runs before approval, applies fromClaude rewrites and optional forced ask/allow/deny. Native approval is recomputed from rewritten arguments. A forced ask ignores saved grants and carries its actual asking rule name in the approval descriptor. Source suppresses Always allow for that descriptor. PermissionRequest may deny or allow with another rewrite. Tool execution still uses the ordinary independent workspace/private guards and cancellation check; neither rule allow nor forged tool arguments can bypass them. Source app-owned free tools are exempt from per-tool events, including native skill-reader aliases; batches still include their replies.

PostToolUse/Failure receives the current rewritten arguments, tool-use ID and actual result. Rules may replace output or append context; pre-step notes follow post-step notes. PostToolBatch receives current inputs and final replies and may append to the last tool message or stop. Completed effects remain in checkpoints. Stop may add a synthetic user continuation without repeating earlier effects, with Source's eight-consecutive and 48-total bounds. A tool batch resets only the consecutive count. Explicit stop returns a reason-only nativeRuleStop field; raw Fired metadata travels transiently through AgentEvent::Rule rather than being saved in messages.

PreCompact may block automatic summarization or add Source's exact custom-instructions suffix after the existing summary prompt. Existing summarize callers retain their signatures/behavior through the additive summarize_with_instructions API. PostCompact starts an app-owned non-awaited event, preserving Source overlap with subsequent work. Non-cancelled provider failures start the corresponding owned StopFailure event and use structured provider HTTP status for Source error classification. Rule failures are distinct and do not recursively trigger StopFailure.

## Native boundaries and remaining integration

Source catches page-side rule failures and proceeds; this native bridge deliberately fails closed on runtime/matching/cancellation errors, as required for the application's execution boundary. It does not reinterpret a rule error as permission to continue.

Existing native tool protocol replies are JSON strings. Their unmodified wire representation stays intact. For failure/shell facts only, the adapter derives Source's `Error: ...` / `Exit code N` classification from native result fields; an explicit replacement is then exposed directly as Source specifies. This is an adapter for the native protocol, not a claim that the whole original tool presentation already matches.

UTF-16 cut points retain a valid Rust string prefix when Source would split a surrogate. The existing Rust JSON representation cannot carry an unpaired surrogate; this limitation remains explicit.

This unit does not add plan/subagent loops, external CLI-harness hook routing, manual UI compaction/model-switch hooks, or the Rules settings screens. Those remain separate work. Source's concurrent quiet-read tool scheduling also remains outside this hook bridge. No screenshot parity is claimed by these backend tests.

## Verification

`tests/agent_rules.rs` has 20 owned integration tests and 47 actual Source VM comparisons: prompt notes/transforms, canonical user counting, deny, rewritten inputs, post-output/context order, facts/aliases, free tools, Stop caps and provider error classification. The tests cover real loopback request bodies, prompt rejection before any model request, forced ask versus saved grants, rule-driven rewrites into private/outside paths, cancellation before writes, post success/failure/batch, no-effect replay across Stop continuation, both Stop caps, explicit stopped reason, and automatic compaction instructions/blocking with retained PostCompact.

`tests/rules_runtime.rs` additionally exercises the owned event/authoring lifecycle. Existing agent, automatic compaction, command-agent and usage regressions remain enabled. Test fixtures use owned temporary workspaces and private loopback peers only; no real credentials, services, hooks or user project files are used.
