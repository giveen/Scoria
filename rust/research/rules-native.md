# Native Rules port

The original Rules feature enforces application-side behavior at 17 agent events.
The older native string-list settings merely add prompt text; they do not replace
the source hook engine. Full Rules behavior and its settings editor remain open.

The first native core unit implements handler-result interpretation, prompt
verdicts and result merging. It preserves exit-2 event behavior, failure handling,
legacy/current permission responses, updated inputs/outputs, context and display
messages, Stop/impossible verdicts, and deny-over-ask-over-allow precedence.
Handler and verdict text is bounded by the source 10,000 UTF-16-unit limit.

One differential test runs 2,868 cases against the unchanged original Rules
methods across all 17 events. It covers successful/error/timed-out replies,
malformed JSON, plain text, permission responses, verdicts, long Unicode text and
three-result merge combinations. The oracle decodes stdin as streaming UTF-8 so
a multibyte character split between pipe chunks cannot corrupt fixture data.

This is a pure backend foundation. It does not yet execute a handler, trust a
project file, contact a model, change agent execution or add a settings control.
Remaining units include matching/conditions, import/validation, project-file
trust, bounded command/HTTP/prompt execution and cancellation, all agent event
hooks, journals, composition/adaptation, history trials and the complete editor.
Native strings replace a lone surrogate created at a UTF-16 cut boundary with
the replacement character; full invalid-surrogate round trips remain unverified.
