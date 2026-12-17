# Rules visual reference

`rust/scripts/capture-rules.py` captures the real Electron app on a private
software display, with an owned home/profile and inert model/account adapters.
It invokes the unchanged Source RulesSettings methods and records actual DOM
geometry, computed typography, menu styles, source-file hashes and 15 unaltered
frames. No hooks, authoring model calls or external requests execute.

The shared cases are `rust/visual/fixtures/rules-editor.json`. Reference states
cover the wall and footer, mixed condition/action editor, model/when/step/field/
operator/shell menus, both library tabs, command/HTTP/prompt handlers, imported
unsupported-helper warning and an untrusted-project banner. The last banner
uses an explicitly controlled, inert project snapshot; it is visual evidence,
not a trust-protocol test. Native trust behavior has separate store/runtime tests.

The successful reference run has zero renderer errors and no attempted external
requests. Frames and the inspection report are under `rust/visual/rules-original`.
This reference capture alone does not establish native visual parity. Native
physical comparisons, motion, focus, text wrapping and real backdrop blur remain
independently reviewable work.
