# Native Rules actions

`rules::execute_action` connects rule actions to an application-owned host. It
implements allow/deny/ask/context/keep-going/stop, notifications and journal
requests, check failure handling, synchronous command/HTTP results, owned async
handler admission and prompt-verdict requests. Template references follow the
original facts/extra precedence, object JSON formatting, array and string property
access. Missing values produce empty template text. Native property lookup accepts
own data properties, excluding JavaScript prototype properties.

The differential test calls the unchanged original `act` function, exposed only
inside its test VM. It compares 1,472 results and exact host requests across all
17 events, action defaults, quick-event timeouts, effort propagation, check exit
codes/timeouts/errors, prompt language and escaped placeholders. Effects use
in-memory fixtures: no shell, HTTP, model, notification or user journal is used.
An additional test requires cancellation to prevent all host calls.

The host must own approval and unique handler IDs, await/reap synchronous work,
retain asynchronous tasks across turn completion, and cancel/reap those tasks at
application shutdown. Its prompt implementation must enforce timeouts and
cancellation. Handler JSON and facts do not authorize any effects. Callers must
select validated rules from user storage or exact-content trusted project
storage, propagate matching/cancellation errors and repeat independent tool
guards after input rewriting. This API is not yet wired into the native agent
loop or the Rules settings editor; it does not make the old prompt-string list
an enforcement engine.
