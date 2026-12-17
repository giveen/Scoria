# Native legacy MCP SSE

The native client now implements the legacy HTTP/SSE transport selected by
`desktop/mcp.js`: a GET event stream supplies the same-origin POST endpoint;
JSON-RPC requests and notifications go to that endpoint and replies arrive on
the stream. `auto` attempts Streamable HTTP first and then SSE, with the
original 20-second connection budget per attempt. Explicit `http` does not
silently select SSE. Snapshots retain the actual connected transport.

The adapter uses the already-installed reqwest and rmcp clients. There is no
Electron process, browser session, global timer or detached reader. Dropping or
closing the transport closes its stream and signals all in-flight POSTs. Normal
MCP request cancellation sends the real protocol cancellation notification and
leaves the session usable. The original configuration approval requirements
remain enforced before any connection or imported command can run.

Custom headers are sent on GET and POST. GET requests accept `text/event-stream`;
POSTs use JSON and the negotiated MCP protocol version. Endpoint URLs and
redirects must stay within the configured origin, so a server cannot forward
those headers elsewhere. The event decoder handles fragmented UTF-8, initial
BOM, LF/CR/CRLF boundaries, multiline data, comments, event ids and retry
intervals. Each event is bounded to 16 MiB. A normal stream interruption retries
using Last-Event-ID; invalid endpoints, invalid content types and permanent HTTP
responses close the transport. Reconnect waits are owned by the receive future
and cancel when it is dropped.

`tests/support/mcp_sse.cjs` invokes the actual installed MCP SDK Client and
SSEClientTransport used by the original app. Its disposable Python peer returns
Unicode tool, resource and prompt results, skips malformed events, and interrupts
an active stream. The native path also matches the reference Node timer clamp
for oversized retry values, avoiding an out-of-range native timer.
The native `sse` and `auto` paths must produce the same four results, reconnect
with the last event id, preserve custom headers, and send the negotiated version.
Separate actual-network tests cancel endpoint initialization and a pending tool
call, and refuse cross-origin endpoints/redirects before a POST. Decoder tests
exercise every split point in a Unicode/CRLF fixture and the event-size boundary.
The existing stdio and Streamable HTTP tests remain unchanged.

The isolated checkpoint over `bba7609` passed the full Rust suite, all-target
Clippy with `-D warnings`, formatting, and Windows GNU all-target checking.
The final timer-boundary follow-up passed the same focused transport tests and
checks. No installed MCP server, real account or external model was used.

This closes the legacy transport gap only. Automatic startup/discovery,
shared service ownership across windows, live catalogue refresh during an agent
turn and complete MCP settings presentation still require independent work.

The original `McpManager.connect` configures HTTP headers for both transports.
It supplies no SDK `authProvider`, and its settings expose no MCP OAuth sign-in
flow. Configured headers are the original remote-authentication interface;
the SDK's optional OAuth support is not an additional original app feature.
