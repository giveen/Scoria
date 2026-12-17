# Windows routine power watchdog

The Windows native backend now launches Scoria itself in a detached keeper mode,
before GPUI initialization. That keeper runs the source-compatible PowerShell
watchdog with a UTF-16LE encoded payload. It requests system activity while
routines are enabled and, when selected, temporarily changes the active plan's lid
action and battery sleep timeout. The watchdog retains the original values in
`awake-restore.json` and watches its own `awake-PID-counter.flag` and the main PID.
Removing the flag or losing the app restores the saved values. A replacement
watchdog waits for the previous process to finish restoring settings.

Startup removes stale flags and gives the previous helper the source's eight-second
recovery interval before replaying a remaining recovery record. Recovery validates
scheme/setting arguments and invokes `powercfg` directly. A recovery failure or
timeout retains its record and stops a replacement helper from overwriting it.
This failure handling is stricter than the source's silent recovery-command errors;
that difference is recorded here and has not been waived or gated as equivalent.

Verification:

- `tests/awake_windows.rs`: two tests, including eight cases invoking actual original
  `desktop/awake.js` for exact script text and recovery argv; real owned fixture
  processes check UTF-16 payloads, distinct flags, restore-before-replacement ordering,
  descriptor/process cleanup and failed-launch cleanup without any host power changes.
- Linux awake/controller/logind tests continue to pass against private services.
- Windows GNU library, application and all-target compile checks pass locally with
  Rust 1.100.1 and MinGW. These are compile checks, not Windows runtime evidence.

Actual Windows PowerShell/powercfg execution, Modern Standby, battery/lid hardware,
crash recovery under real Windows job policies and packaged-app launch remain
unverified. macOS inhibition has a separate [backend and fixture evidence](macos-awake.md). CI now builds
native Windows/macOS release binaries; those artifacts are build evidence and do
not constitute complete packaging or platform runtime validation.

API references: [Windows execution-state requests](https://learn.microsoft.com/en-us/windows/desktop/api/winbase/nf-winbase-setthreadexecutionstate)
and [process creation flags](https://learn.microsoft.com/en-us/windows/desktop/ProcThread/process-creation-flags).
