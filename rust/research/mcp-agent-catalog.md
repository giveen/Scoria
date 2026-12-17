# Agent access to MCP resources and prompts

Connected, user-approved MCP servers now expose the original four helper schemas
to native agents: `mcp_list_resources`, `mcp_read_resource`, `mcp_list_prompts`,
and `mcp_get_prompt`. Helpers appear only when their respective catalogue has
items. Discovery follows advertised capabilities, so a resource-only server
does not receive an unsupported `tools/list` request or prevent agent startup.

The helper lists retain the source projection and pretty JSON. Resource reads
join text parts, label binary blobs by MIME type and retain the original empty
resource text. Prompt messages use the original JSON representation. A server
can be selected by its configured name or id; application-owned ids remain
authoritative. Unknown/disconnected servers return errors. Calls use the existing
cancellable native MCP transport, and a cancelled read leaves its session usable.

The normal native approval path protects these calls. A server's `readOnlyHint`
cannot bypass Ask mode, matching the original app. Full access bypasses the
per-call prompt; denied calls make no resource/tool request. Native Auto still
uses conservative approvals; the source's complete Auto permission classifier
remains open with the wider agent harness.

One model test executes the unchanged original schema builder and `AgentTools`
helper methods against fourteen fixture results, and characterizes the original
Ask/Auto/Full decisions for an annotated read-only tool. Three protocol/agent
tests use real disposable MCP stdio peers and a loopback model service to verify
the four-helper request loop, name/id routing, exact tool-result text, denial,
resource-only capabilities, unknown-server rejection, cancellation notifications,
session reuse and read-only annotation approval behavior. Existing transport,
agent and compaction tests remain part of checkpoint validation.

Discovery is currently refreshed for each agent run. Live catalogue changes
within a running turn, source server ordering, independent recovery when one
server's discovery fails, resource-template UI, OAuth and the complete
settings/approval presentation remain open. Tool results remain data and cannot
change the app's permission mode.

Legacy SSE and HTTP-to-SSE fallback are implemented in the separate
[transport follow-up](mcp-legacy-sse-native.md), including actual SDK differential
tests and owned-session cancellation checks.
