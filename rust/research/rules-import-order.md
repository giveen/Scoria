# Imported rule serialization order

Source `src/settings/rules.js320–341` uses object-rest destructuring to omit `if`, `statusMessage` and `once` from a Claude handler, preserving the relative order of every surviving field. Its rule literal constructs `id,on,event,name`, optional `matcher`, optional `ccIf`, then `if,then,from`. The `from` object is `kind,file?,scope?`.

Native serde_json uses preserve_order. `Map::remove` swap-removes a field, moving a surviving field into the deleted position. For example, importing a handler ordered `type,preservedFirst,statusMessage,command,once,if,timeout,preservedLast` previously produced `type,preservedFirst,timeout,command,preservedLast`; Source produces `type,preservedFirst,command,timeout,preservedLast`. The importer also appended optional matcher/ccIf after from, unlike Source. Value equality did not expose either difference.

The importer now uses stable retention for the three omitted fields and constructs optional rule fields in Source order. No import meaning, origin metadata, validation, callback policy or rule IDs change. Unknown/nested fields retain their original order and contents. The existing JavaScript serializer supplies binary64 number rendering and numeric-key ordering.

`tests/support/rules-import-order.cjs` loads the full original Rules module unchanged and invokes importClaude, adapt and revise with scripted completion callbacks. Imported IDs are normalized in place solely for comparison. No handler is executed and no actual inference, network service or user settings file is accessed.

The new two owned regressions compare 32 exact serialized imports and 24 imported-rule authoring cases across Linux, macOS and Windows, capturing 48 exact adapt/revise callback message sets. Cases vary all matcher/ccIf presence combinations, removed fields before/interleaved with surviving fields, command/http/prompt/MCP handlers, unknown nested fields, insertion-sensitive names and numeric keys. One existing JavaScript-coercion test is reused by the test module as in composition tests. Both new tests were observed failing before the production change: the serialization test exposed timeout moving before command, while the chained test exposed the same change inside actual authoring prompt strings. Both pass after the fix.

Focused validation ran 13 Rust tests: import ordering3 (two new plus the reused coercion test), existing validation2 (924 Source cases), and existing composition8. This is serialization/backend evidence; it does not claim Rules settings screen parity.
