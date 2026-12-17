# Native shell and Git tools

`commands.rs` executes the platform shell and Git through the real agent tool loop.
Its public execution API requires an application-owned approval boolean. Tool
arguments cannot grant approval or claim read-only status. The live app-owned
Ask/Auto/Full mode follows the [source permission classifier](permissions.md): Ask
still requests approval for shell calls while recognized read-only Git queries are
quiet. Cancellation while approval is pending prevents a late Yes from starting a
command.

Source contracts ported from `desktop/tools.js` and the platform schema factory:

- Linux bash, macOS zsh, Windows PowerShell 7 when a normal install passes its version
  probe, otherwise Windows PowerShell 5.1. Scripts are non-interactive, have null
  stdin, source locale/UTF-8 setup and no console flash on Windows.
- Shell timeout defaults to 120 seconds and clamps to 1–900; Git uses 120 seconds,
  identity/version probes 10. Output retains the first 12,000 and last 18,000 UTF-16
  units, counts omissions, strips terminal escapes, decodes UTF-8 across arbitrary
  pipe boundaries and normalizes carriage-return progress. Memory remains bounded
  while both output streams continue draining.
- Unique private temporary script directories and create-new files are removed on
  success, failure or future cancellation. Unix directory/file modes are 0700.
- Cwd passes the existing canonical workspace/private-root guard, including symlink
  resolution. Shell text also refuses a literal private-root address as in the
  source. This is not an OS sandbox: approved arbitrary code can access anything
  its account can access. The app-owned permission path remains essential.
- Git arguments never pass through a Unix shell. The source legacy quoted-string
  argument form is also accepted. Source core flags disable quoted paths, color and
  pager. Identity-requiring commands use process-only `-c user.name=Scoria` and
  `-c user.email=scoria@localhost` only when `git config user.email` is absent.
  User/global Git configuration is never written for that fallback.

Execution uses Tokio nonblocking pipes, without a blocking reader thread for each
stream. A normal command exit drains remaining output until EOF or the source 800 ms
grace period, so a background descendant cannot strand the tool call. Background
servers deliberately survive normal command completion **and application quit**,
matching the source's deleted job registration and post-exit kill refusal. Active
commands are cancelled on Stop, timeout, dropped execution future or actual Quit.
Reaping and revoking kill authority share one mutex; a completed/reused PID is never
retained as a future kill token. No process discovery or process-name killing is used.

Unix commands receive their own session and process group through `setsid`, matching
source detached spawning and removing the controlling terminal. Windows uses a private Job Object
and a script gate: user code/Git argv is released only after successful job
assignment, so descendants cannot start before containment. The job has no
KILL_ON_JOB_CLOSE flag because normally completed source servers must survive.
TerminateJobObject is used only while the command's parent remains active. Failure
to assign a job refuses execution before releasing the gate. OS kill failures are
reported rather than silently waiting forever.

Validation uses only owned temporary directories, repositories, child processes
and loopback providers. Eleven backend tests cover source Output/timeout/schema
differentials; UTF-8/ANSI/noninteractive execution; script cleanup; private guards;
literal Git arguments and unchanged configuration; cancellation/timeout/active Quit;
future Drop; inherited-pipe grace; a detached owned session; and completed background
survival through Quit. Eight loopback agent tests exercise the production
Ask/Auto/Full/decline/cancellation path, live downgrade, discovery-owned MCP hints,
private Git guards and model argument spoofing.

`scripts/record-command-schemas.cjs` records the actual source factory's two schemas
for all three platforms into compiled JSON; tests reevaluate the actual source and
compare it with the shipped schemas. Linux checks exercise real commands. Windows
GNU all-target compilation is checked; native Windows/macOS runtime validation is
still required. Broader agent tooling remains open; the subsequent
[purpose-card unit](approval.md) implements the composer card and scoped ASK grants.
these checks do not establish complete agent parity.

The private Xvfb/lavapipe script `scripts/smoke-native-commands.py` passes 14 physical
checks against a pinned executable: actual Ask Allow/Decline, quiet read-only Git and saved
stdout, composer Stop, another turn after Stop, and actual Ctrl-Q cleanup of an
owned descendant. Captures and report are in `visual/native/commands-smoke/`.
`tests/commands_windows.rs` supplies native Windows runtime cases for UTF-8,
non-interactive PowerShell, active Job Object cleanup and normal background
survival; their presence and cross-compilation do not establish a Windows run.

These command regression captures exercise native interactions. The subsequent
purpose-card unit includes four actual original/native visual pairs; the broader
agent harness and card animations remain open.
