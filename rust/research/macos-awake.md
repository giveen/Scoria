# macOS routine sleep inhibition

The native backend holds an owned `caffeinate -i -w <app PID>` process while
enabled routines need the app. This requests idle-system sleep inhibition without
holding the display awake. Selecting lid inhibition checks `AppleClamshellState`
with `ioreg`, then runs the original administrator-authorized AppleScript watchdog.
Its per-helper flag and the app PID control restoration of `pmset disablesleep`.
Removing the flag or losing the app lets that watcher restore sleep.

Authorization refusal keeps the idle assertion active and clears only the
in-memory lid selection, matching the original. It does not repeatedly prompt.
Explicitly selecting the lid option retries authorization. A selection epoch
preserves an off/on cycle even when background reconciliation coalesces it.
No-lid and failed-query cases skip authorization. Queries have bounded output and
a three-second deadline; child processes and flags are owned and cleaned up.

Verification: three macOS-backend tests use actual original JavaScript for five
script/refusal/no-lid cases and isolated executable fixtures for process lifetime,
refusal, retry, stale flags and cleanup. Five controller tests, the logind test,
two Windows watchdog tests and eight physical Linux Awake regression checks pass.
These fixtures do not execute host power commands. Actual macOS authorization,
lid hardware, privileged watcher restoration and packaged application behavior
remain unverified.

The idle assertion follows Apple's [caffeinate implementation](https://raw.githubusercontent.com/apple-oss-distributions/PowerManagement/main/caffeinate/caffeinate.c).
