# Project instructions in native agent requests

The native agent reads the selected project's `AGENTS.md` at the start of each
agent run. Filename matching is case insensitive, `agents.md` precedes `agent.md`,
and the original filename is kept in the prompt. Source-compatible decoding reads
at most 32 KiB, removes the initial BOM, normalizes CRLF, applies JavaScript trim
rules, and marks a truncated file with the original request to read its remainder.

The app determines project ownership from saved chat metadata: a `space` string
denotes an app-owned chat workspace, which skips project instructions. A selected
project inside the Chats directory remains a project. The file cannot set
`AgentContext.project`, change full-access mode or grant approval. Its original
prompt explains that user instructions and approval rules take precedence.

Two loader tests execute the actual unchanged `desktop/tools.js` guide function
and `src/agent/agent-prompt.js` prompt builder. Thirteen Linux fixture cases cover
names and precedence, BOM/CRLF/JavaScript whitespace, exact limits, split UTF-8,
invalid bytes, absent/directory files and a private-store symlink. The source
counterpart is run only against disposable fixture directories. Relative paths
and non-regular files are unavailable; Unix opens are nonblocking to avoid FIFO
hangs if an entry changes during inspection.

A native agent loopback test sends three runs through an owned fake provider.
It checks current instructions on repeated project runs, omission in an owned
workspace, and denial of a write even when the file says every write is approved.
No file effect or real inference request is performed.

The existing native filesystem scope also rejects symlinks escaping a project;
the original guide loader can follow a non-private link outside it. That policy
difference remains open with the wider filesystem permission migration. Nested
instruction discovery, imports such as `@file`, the complete agent prompt, and
the full source harness remain separate migration work.
