# Application-owned Rules runtime

`rules/runtime.rs` connects the committed Rules service, event dispatcher/action host and handler backend. It does not add a global manager, infer a home directory, create an inference client, read accounts or wire UI/agent/main events. Those application hooks remain a separate integration unit.

## Origin and context

`RulesRuntime::new(home, private_root, notifier)` requires explicit absolute roots. `with_environment` additionally accepts a complete environment snapshot and a `Commands` owner for isolated tests. The runtime owns its RulesService and Handlers together. A capture/profile must supply a home inside its owned profile rather than the real user home.

`fire` obtains its own `SelectedRule` handles from that service. Only the service constructs those handles; their private origin comes from the user file or a reviewed project snapshot, never `scope`, `from` or `approved` fields in JSON. The application effect host is private and exists only around an immutable event grant containing that selection. It has no public raw constructor and no shared mutable current-rule slot. Event preflight/matching/validation still happens in the committed dispatcher before effects.

Source's three-second project snapshot behavior is retained: old reviewed bytes stay paired with their reviewed digest until refresh/invalidation. A changed unreviewed file cannot supply newly executed actions. The runtime does not replace that behavior with a fresh-file read at every action.

`EventContext` carries application-owned HookContext, language, turn cancellation, eligibility and an optional prompt callback. Eligibility defaults false. The runtime rejects relative cwd and cwd resolving into its private root before rule effects. Empty cwd falls back only to the explicitly supplied home. The caller must derive eligibility from saved workspace kind, protection and read-only state; model facts cannot enable it. A serialized `facts.extra.cwd` can follow Source's payload precedence but cannot change actual process cwd, environment or origin approval.

## Retained work and shutdown

All synchronous handlers, Source async handlers and prompt callbacks enter a retained task registry on the existing Commands Tokio runtime. No duplicate process owner or new runtime is introduced: Handlers and Commands retain their existing process/HTTP cancellation and reaping contracts. Action IDs are generated internally and cannot be supplied by model JSON.

Synchronous waiters cancel their job when dropped, while the manager retains the task until joined. Source async actions disarm the turn waiter and do not watch turn cancellation; they survive turn completion/cancellation and remain application-owned. Finished handles are joined before later eligible events and after event completion. There is a native limit of 1,024 retained tasks; excess admission is an explicit error rather than a silent drop.

`begin_shutdown` closes admission synchronously and signals every admitted job. Calling `shutdown()` also closes admission immediately, before its returned future is polled. Shutdown serializes joins, cancels handlers and waits for owned cleanup. If its future is dropped midway, unjoined handles return to the closed registry for a subsequent shutdown; they are not detached or forgotten. Concurrent shutdown/reap operations share the join lock. Callers must retain and await shutdown during app exit.

`fire_blocking` and `shutdown_blocking` use the same existing runtime for the native synchronous agent and GPUI background workers. They must run off the UI thread and outside Tokio; nested Tokio calls return an error. App quit should close admission before scheduling its off-UI shutdown worker and must retain/await that worker. The manager is not a replacement for shutdown of unrelated provider/CLI/browser owners.

## Source effects and callbacks

Only synchronous non-check handlers receive the Source `CLAUDE_EFFORT` override. Async handlers and checks retain the ambient value; all may receive effort metadata in JSON input. HTTP retains the backend's Source allowlisted ambient-header behavior and ignores command-only extra environment.

The prompt callback is caller-supplied and receives owned messages/action/chat plus cancellation and deadline. Its future must own and stop/reap any work it starts; detached inference violates the API contract. Callback cancellation is signalled before dropping its future. Native prompt work has a default 30-second bound, configurable through the action timeout with the backend's 1–3600s clamp. Source's page-side prompt action itself relies on its caller's request lifecycle rather than enforcing this timer. No actual inference is used in this unit's tests.

Prompt failures retain Source verdict semantics: a missing/unreadable answer records failure without inventing an allow/deny; `onFailure:block` is not interpreted by Source's prompt verdict helper. Cancellation and application shutdown return an event error. Live integration must fail closed on event/matching/cancellation errors and still revalidate rewritten tool inputs through normal execution guards.

Notifications use Source identity `rule:<chat>:<rule-id>`, rule name and expanded text. Journaling is best effort, as in Source's discarded asynchronous log errors: a persistence failure cannot erase an already computed deny/block. A bounded error-only diagnostic ring (64 entries, at most 4,096 characters each) records such failures for caller inspection; no alternative plaintext persistence is created.

## Evidence

`tests/rules_runtime.rs` uses owned temporary roots, direct fixture Node children and private loopback HTTP only. It verifies forged project scope rejection, reviewed snapshot pairing, default eligibility/private cwd/closed admission, real sync/async/check effort behavior, serialized-cwd independence, async survival after turn completion, distinct simultaneous child jobs, shutdown/group reaping, owned stalled HTTP transport closure, prompt cancellation/deadline/drop, cancellation-safe shutdown handle retention, off-UI blocking wrappers, notification identity, and journal failure preserving deny. The fixture programs never run user hooks or touch real profiles/accounts.

The original action/fire/handler/service source differential suites remain the behavior reference for parsing, matching, ordering, merge precedence and handler outcomes. Runtime tests exercise their concrete application ownership bridge. This backend unit has no new screen and makes no claim that live Rules UI/agent hooks are complete. Native Windows/macOS execution still needs their CI/runtime coverage; Linux child-process tests are not evidence of execution on those OSs.

## Owned non-awaited events and authoring extension

`start_event` supports Source's non-awaited PostCompact and StopFailure calls without detaching their effects. It copies all borrowed context, owns the whole event on the existing Commands executor and retains its handle in a separate event registry. Such an event never attempts to reap its own registry. Shutdown first signals both registries, joins events without holding the effect-join mutex, then joins effects. Dropped shutdown futures return unjoined event handles to their registry as well. The shared 1,024-task limit includes both kinds of work. Event failures enter the existing bounded diagnostics; they do not become a successful event result.

`work(cancel, closure)` and its off-UI `work_blocking` wrapper retain Rust application authoring work in the same effect registry. They do not grant handler execution approval from JSON. The closure receives the owned job cancellation token and returns an `EffectFuture`; that future must own/reap its inference or child work on Drop and enforce its deadline (the Composer supplies its bounded deadline). Work must not recursively invoke fire/work/reap/shutdown. Closing the app cancels and joins it even if GPUI does not drop a pane entity. Dropping the waiter cancels work while retaining its handle for shutdown. Cancelled/closed admission rejects before invoking the closure.

The expanded runtime suite has 18 tests: the original 12 plus owned stalled-event HTTP overlap/shutdown, copied event context/reaping, authoring cancellation/shutdown, blocking admission, dropped authoring waiter and dropped event-shutdown cleanup. No real user hooks or inference are run.
