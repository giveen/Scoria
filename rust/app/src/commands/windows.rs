//! Private Job Objects contain only a command launched by this service.
use super::*;
use std::ffi::c_void;
type Handle = *mut c_void;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn TerminateJobObject(job: Handle, code: u32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtResumeProcess(process: Handle) -> i32;
}
pub(super) struct Group {
    handle: usize,
    active: Mutex<bool>,
    contained: bool,
}
impl Group {
    pub(super) fn new(child: &Child, contained: bool, _anchored: bool) -> Result<Self> {
        let process = child
            .raw_handle()
            .context("Command process handle unavailable")?;
        // No KILL_ON_JOB_CLOSE flag: completed source commands may leave servers alive.
        let handle = unsafe { CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        ensure!(
            !handle.is_null(),
            "Create command job: {}",
            std::io::Error::last_os_error()
        );
        if unsafe { AssignProcessToJobObject(handle, process) } == 0 {
            let error = std::io::Error::last_os_error();
            unsafe { CloseHandle(handle) };
            bail!("Assign command job: {error}");
        }
        if contained {
            // The owned child starts suspended, so descendants cannot escape Job assignment.
            // Native declaration: winsiderss/phnt ntpsapi.h, NtResumeProcess(HANDLE)->NTSTATUS.
            let status = unsafe { NtResumeProcess(process) };
            if status < 0 {
                unsafe {
                    TerminateJobObject(handle, 1);
                    CloseHandle(handle);
                }
                bail!("Resume owned handler: NTSTATUS0x{:08x}", status as u32);
            }
        }
        Ok(Self {
            handle: handle as usize,
            active: Mutex::new(true),
            contained,
        })
    }
    pub(super) fn poll(
        &self,
        child: &mut Child,
    ) -> std::io::Result<Option<std::process::ExitStatus>> {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let status = child.try_wait()?;
        if status.is_some() && !self.contained {
            *active = false;
        }
        Ok(status)
    }
    pub(super) fn finish(&self) {
        *self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
    }
    pub(super) fn kill(&self) -> std::io::Result<()> {
        if *self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            if unsafe { TerminateJobObject(self.handle as Handle, 1) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(())
    }
}
impl Drop for Group {
    fn drop(&mut self) {
        let _ = self.kill();
        unsafe { CloseHandle(self.handle as Handle) };
    }
}
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}
fn prelude(dir: &Path) -> String {
    format!(
        "\u{feff}$ProgressPreference = 'SilentlyContinue'\n[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)\n$OutputEncoding = [System.Text.UTF8Encoding]::new($false)\nif ($PSStyle) {{ $PSStyle.OutputRendering = 'PlainText' }}\nwhile (-not (Test-Path -LiteralPath {})) {{ Start-Sleep -Milliseconds 10 }}\n",
        quote(&dir.join("go").to_string_lossy())
    )
}
pub(super) fn shell_script(command: &str, dir: &Path) -> String {
    format!(
        "{}{command}\n$openghostOk = $?\nif (-not $openghostOk) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}; exit 1 }}\nexit 0\n",
        prelude(dir)
    )
}
pub(super) fn git_script(args: &[String], dir: &Path) -> String {
    format!(
        "{}$scoriaGitArgs = @({})\n& 'git' @scoriaGitArgs\nexit $LASTEXITCODE\n",
        prelude(dir),
        args.iter()
            .map(|arg| quote(arg))
            .collect::<Vec<_>>()
            .join(",")
    )
}
