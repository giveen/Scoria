# Live native plans

The native agent now uses the committed pure AgentPlan/PlanProof port in its
actual tool loop. The original `Chat.usePlan`, `proveStep`, `planSeen`, notes,
`rulePlan`, `planNudge`, `planBack`, and `proofAudit` are the behavioral references.
`record-live-plan.cjs` obtains the actual tool schema, app-note text and undone
tool replies from the original VM; the generated asset records source hashes.

`AgentContext.plans` is application-owned and absent for unsupported side/helper
contexts. Its `PlanContext` holds the per-conversation shared `PlanState` and an
owned proof callback. Work/check/answer counters and the actual proof journal
survive normal turns in memory. The journal is transient like the Source conv
journal; every accepted plan revision is persisted on its owning assistant
message's `plan`, through the existing checkpoint/save/protection pipeline. An
imported plan starts observing new work without inventing prior evidence.
Like Source Chat.trim, the native cache retains two idle journals in addition
to the displayed and worker-owned ones. The limit is recorded from actual
WARM_CHATS. Releasing the final worker Arc makes an idle journal eligible for
eviction; durable assistant plan snapshots remain untouched.

The plan tool bypasses ordinary approval and per-tool Rules hooks, as Source
does. Apply validation precedes TaskCreated/TaskCompleted; those real Rules
events precede proof and persisted mutation. A block returns the exact original
refusal and leaves the plan open. Native tool results are translated to Source
observation text (including actual command exit codes and readback contents).
Denied actions, errors, cancellation and unfinished work cannot earn proof.

Done invokes the native proof reader with the same turn cancellation and a
bounded deadline. Missing or malformed proof callbacks explicitly refuse the
step. Refusals preserve gate/journal observations for a later retry and may
return actual pictures after the tool results. A successful gate records its
actual `by` and `saw` evidence on the closed step. NativeProofIo owns project,
file, document and PDF reads, privacy checks and cancellation; its separate
research report describes those adapters and limits.

The separate document judge runs on the resolved turn model with the original
last-three-user request, actual document facts, no tools, no retained SDK turn
session, the Source 400-token answer budget and the shared usage ledger.
Its callback reuses the existing owned completion future. Dropping that future
cancels and joins its provider worker; no detached inference worker is introduced.
A regression runs the real judge from a gate-like Tokio executor: invoking the
synchronous transport directly there would panic on nested block_on. The owned
worker avoids that boundary and retains the reader's deadline/cancellation.

The actual renderer callback now uses an isolated app-owned Chrome profile and
real CDP phone/desktop light/dark observations. It shares no live browser/tool
session. Missing required preview is an explicit refusal. Native navigation
continues to enforce the existing project admission policy, including redirects;
the original preview can follow an outside-project 302. This is an explicit
safety difference, not an assertion of identical redirect behavior. A
conversation-owned running-server registry callback remains subsequent work;
no host port scan or invented server list is used.

Open plans are reminded only when their latest lines have not already appeared
in the active request, including after compaction. Six actual work calls without
a plan produce one Source nudge. Stop Rules retain precedence over plan returns.
Open steps cause at most two returns per turn, respecting wait/quiet/cancel and
noted finish reasons. A substantial answer counts only within its own turn and
uses the original answer-preserving continuation. Finished-plan source audits
run once. The native flat transcript tags generated notes with
`nativeAgentNote`; this preserves Source's nested assistant-step distinction so
app notes neither hide the finished island nor masquerade as the user's request.
Existing provider wire conversion omits this application metadata.

The native PlanIsland reads actual saved plan revisions. It has active, waiting
and finished capsules; an expandable count/steps/proofs/evidence panel; complete
proof folding; keyboard, Escape and outside-click behavior; and protected-owner
guards. It measures the actual main and adjacent header layouts for the Source
12px gaps, 150/162px ring hysteresis, 30px cutoff and 160ms settling. Waiting
light uses native inset shadows and a reduced-motion-aware breathing animation.
The Source and native frames use the same owned fixture. The existing native
header/sidebar/transcript differences remain visible in the paired captures.
The Source whole-panel morph, word blur/slide and proof-height interpolation
remain separate animation work; static endpoint captures do not establish those
motions or full application visual parity.

Source differential tests cover 24 view states, note deduplication, all seven
languages of verification labels (49 label cases including JS missing/null and
coercion boundaries), real Task block ordering, continuation/wait/quiet/finish
semantics and the once-per-turn nudge. Owned HTTP agent tests execute actual
file readbacks and the actual proof gate, persist successive plan revisions,
reject unavailable/malformed proof, and join cancellation before returning.
GUI fixtures use isolated Xvfb/lavapipe, disposable profiles and owned loopback
model peers. Source capture runs with external requests blocked. No account,
paid model service, real user project or host desktop state is used.

Final owned native run: 20/20 checks and seven Source/native endpoint pairs,
binary SHA-256
`3d3d438b5c6739dbd1652f252c4b9d412ba614f1ffe6cc13040a764b6fb4b773`.
The live case executes real file creation/readback, both plan closures, native
proof readers and the separate owned model judge, then verifies durable evidence
and the completed 2/2 island. Nine live-plan tests, two binary judge/cache
regressions and 60 existing agent/compaction/Rules/preview/pure-proof tests pass.

Independent review applied only the frozen Plan, proof-reader, renderer and PDF
follow-up files over `c00b795`, excluding parallel chrome/MCP/server work. The
full Rust suite, all-target Clippy with `-D warnings`, formatting and Windows GNU
all-target checking passed. The final app SHA-256 is
`5f1f0ac9966c65b1610c17fd02997a4933e7087708d4bd603c1ac14fc5067cd7`;
all 20 physical plan checks passed again. The seven-pair gallery records that
binary, the raw frames, Source files and both capture reports by hash.
