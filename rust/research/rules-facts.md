# Rule facts and rewritten tool inputs

This unit ports the actual `asClaude`, `fromClaude`, `pathsIn`, `stepFacts` and `inputOf` functions from `src/settings/rules.js`. These are pure data transformations. They do not execute tools, resolve filesystem permissions, trust project files or wire agent events.

## Public API

- `as_claude(name, args, place)` produces Claude-compatible tool aliases and tool inputs.
- `from_claude(name, updated_input, original_args)` maps hook rewrites back to app arguments while preserving the original fields the source preserves.
- `paths_in(command, place)` reproduces the source's command path extraction.
- `step_facts(name, args, StepContext, place)` builds the complete condition/matcher facts.
- `input_of(event, facts, HookContext)` builds handler input using the existing recorded Rules event metadata.

`place` has type `FnMut(Option<&Value>) -> Option<Value>`. A missing property is `None` (JavaScript undefined); explicit JSON null is `Some(Value::Null)`. Returning `None` omits an object property, including replacing/removing a stale spread `file_path`. In path arrays it remains an undefined slot until the source-equivalent filtering step. `identity_place` is the default source mapper. The application must provide its existing path annotation/resolver separately; successful mapping cannot authorize execution.

`StepContext` provides application-owned cwd, optional element facts and a risk flag. `HookContext` provides application-owned chat/cwd, the existing `permissions::Mode` enum, and optional effort/agent data. Chat/cwd are typed strings because the application owns these identities. Event facts are JSON values so missing, null, false, zero and empty strings retain their distinct source behavior. Hook effort and agent values retain source truthiness and field-presence behavior.

## Characterized behavior

Shell tools become Bash or PowerShell; git becomes a Bash command using the source's whitespace-sensitive JSON quoting. Read/write/edit/list/search/fetch/question/helper tools keep their original aliases and argument shapes. Browser tools become `mcp__browser__…`; PDF/video readers become Read and retain their additional arguments. Unknown tools keep their name and spread arguments.

Rewrites follow the source's per-tool rules rather than blindly replacing arguments: shells rewrite only command; git uses the original simple quote/token parser and requires an initial unquoted `git`; writes/edits preserve explicitly supplied null/false fields; Read accepts only a truthy new file path; search/fetch accept only truthy new query/URL. Other tools merge the supplied object/array with their original arguments. Unknown original fields remain intact. The caller must revalidate changed execution arguments against its normal tool/private-folder/approval guards.

Facts retain the native tool name, Claude alias/input, command, path and ordered unique paths, browser path/save destination, URL/host including nondefault ports, query/content, element and risk. Shell paths include cwd. Paths are filtered by source truthiness before string conversion and deduplicated while preserving first occurrence.

The literal `pathsIn` regex is intentionally preserved: it does not extract ordinary `/unix/absolute` paths. Its UNC alternative also requires an additional separator after its two-backslash prefix, so ordinary `\\server\share` is not matched while three-leading-separator variants can be. These source limitations are covered by actual-source tests; they do not weaken the independent native tool guards. Quoted paths, drive paths, home paths, malformed/open quotes, delimiters, repeated paths, JavaScript whitespace and mapper call order are compared directly.

`input_of` uses schema metadata to decide which events receive tool fields. Its `extra` spread follows source precedence and can overwrite base serialized fields; tool event fields overwrite corresponding extra fields, and the final `openghost` object always comes from facts/application context. This is a serialization contract, not permission policy. Runtime integration must derive context/origin outside model arguments and control extra facts itself.

Rust JSON strings cannot represent isolated UTF-16 surrogates. Spreading a malformed tool-argument scalar astral string would split its surrogate pair into separate source property values; the current native scalar-string spread uses replacement characters at that representation boundary. Proper object tool arguments, including arbitrary Unicode field values, retain their values. This does not claim equivalence for that malformed scalar-argument boundary.

## Verification

`tests/support/rules-facts.cjs` loads the actual page-side Rules file in a VM and invokes its public functions. `tests/rules_facts.rs` compares aliases/facts across tool names, missing/null/falsy/scalar/array/object arguments and five mapper behaviors; input rewrites across supported tools; command extraction and URL/IPv4/IPv6/IDNA/custom-scheme hosts; all recorded event contexts; and explicit extra-field precedence. Mapper calls are compared as well as returned values. Tests are pure and perform no filesystem resolution, user commands or network requests.

The backend's existing handler/private-folder tests remain separate. This unit has no new GUI and makes no Rules screen or agent-event integration claim.
