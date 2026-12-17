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

A differential compares 974 cases through the unchanged original `pickToken`,
`addStep`, `fields` and `kindOf` functions. Only DOM rendering callbacks and menu
selection are inert fixtures; the state transformations are original code.
The native controller rejects unknown/stale selections instead of panicking and
caps new block lists at 64. These helpers do not execute rules or trust imports.

This is the editor's state layer. Native wall/editor rendering, motion, drag,
keyboard menus, authoring calls, trust/import/history controls and live hooks are
still being connected; the existing prompt-string settings page is not a full
Rules editor.
