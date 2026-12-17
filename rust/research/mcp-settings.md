# Native MCP configuration controls

The MCP settings page now has an add/edit form with name, transport, command,
arguments, working directory, environment, URL and headers. Save & connect is
an explicit user action that persists the server and starts the existing native
transport. Empty commands/URLs are rejected before saving. Editing preserves the
server id and hidden configuration fields, closes the old client, and reconnects.
Cancel does not change the saved configuration. Removal uses the original second
confirmation and writes successfully before discarding the live configuration.

JSON import accepts the source's `mcpServers`, `servers`, `mcp`, array and single
server shapes, command arrays, quoted arguments, environment aliases and HTTP URL
aliases. The pure parser runs 41 cases against the unchanged original backend and
form helpers, including Unicode whitespace, duplicate keys, numeric-key ordering,
prototype keys and malformed input. Parsing alone never starts a command, and
imported servers remain untrusted until the user deliberately connects them.
That trust step preserves the native port's existing policy; original imports can
connect enabled servers immediately, so exact import/startup lifecycle parity is
still open.

Connections have cancellation flags and per-server epochs. Disconnect, removal,
replacement and owner drop cancel pending initialization/discovery. An old result
cannot reinsert a removed/replaced client. Inspection results are checked against
their original client and selected server before display. A transport regression
cancels before launch and during a delayed real stdio initialization, checks prompt
termination/reaping, and keeps unrelated services untouched.

The [native report](../visual/native/mcp-settings-smoke/report.json) has 15 physical
checks on private Xvfb with a disposable loopback MCP peer. It exercises both empty
form guards, actual HTTP initialization/custom headers, edit/cancel, inert disabled
imports and removal during a delayed connection. All screenshots in that report use
its recorded binary hash. The [three screenshot pairs](../visual/mcp-form-comparison/index.html)
show actual original stdio, HTTP and import forms alongside native controls.
Original captures do not save or connect any server.

The form still differs in grid layout, spacing and card styling. Legacy SSE is
now covered by the [native transport follow-up](mcp-legacy-sse-native.md).
OAuth, discovery, automatic startup, shared multiwindow
service ownership, source status/tool controls and complete settings parity remain
open. These controls do not establish completion of the broader MCP migration.
