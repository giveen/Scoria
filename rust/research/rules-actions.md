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

`RulesService` now selects user rules followed by project rules whose loaded
bytes carry the reviewed digest. The selected handle has private fields; its
application-owned origin is independent of `scope`, `from` or `approved` in JSON.
User files are reread between events. Project snapshots keep the source's
three-second freshness window, with at most 128 cached projects; their rules and
digest remain paired. Trust/save invalidates cached state even on failure. Tests
cover replacement after review, stale-review rejection, expiry, user edits and
forged metadata. The editor must display and submit the digest it reviewed.

`fire` preflights all matching/validation before effects, then polls all selected
rules together while awaiting each rule's actions in order. It retains rule-order
merge precedence, action failures, acted-rule metadata and journal requests. It
does not spawn detached tasks. A 69-case differential checks the actual Source
event executor, including exact effect/journal order; immediately resolved native
actions yield between actions as JavaScript's `await` does. Cancellation and
matching exhaustion propagate as errors. Native events have explicit bounds of
256 candidate rules and 64 actions per rule, checked before any effects. Live
agent hooks, the application effect host and the editor remain pending.
