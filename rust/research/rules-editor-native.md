# Native Rules block editing

The recorded editor specification comes from the actual `RulesSettings` closure:
event groups, tool choices, fields/operators, action kinds, colors and centered
SVG glyphs. Its generator executes the original files in an isolated VM and
records the owning source SHA-256. Run:

```sh
node rust/app/tests/support/rules-editor.cjs /absolute/path/to/Scoria --record
```

The native controller preserves unknown rule metadata while changing the event,
tool matcher, condition field/operator, shell and block lists. Changing the event
retains tool matchers between tool events, chooses commands when entering from
another event, and filters actions/conditions that cannot apply. Risky conditions
use their source `isOn` defaults. New command/check blocks choose PowerShell on
Windows and Bash elsewhere; HTTP/prompt blocks keep source defaults.

A differential compares 1,004 cases through the unchanged original `pickToken`,
`addStep`, `fields`, `kindOf` and text-input handlers. Only DOM rendering callbacks and menu
selection are inert fixtures; the state transformations are original code.
The native controller rejects unknown/stale selections instead of panicking and
caps new block lists at 64. These helpers do not execute rules or trust imports.

The native settings page now uses the Rules wall and block editor, with typed
inputs, keyboard menus, block reordering, import/trust/history and owned model
authoring controllers. Validation and historical matching run off the UI thread;
stale validation and authoring callbacks cannot overwrite another open rule.
The rule-authoring model choice is saved independently of the chat preference.

`rust/visual/rules-comparison/index.html` pairs actual Electron and native frames
and records binary/image hashes. The comparison explicitly does not attest full
application parity. Native opaque menu fallback, missing Source backdrop blur and
motion, locale-specific history formatting, shared settings chrome and real
Windows/macOS physical verification remain open. The lifecycle backend also has
separate remaining plan/helper/notification integrations.
