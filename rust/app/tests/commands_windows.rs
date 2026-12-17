//! Native Windows tests use only owned PowerShell children and private temp files.
#![cfg(windows)]
use scoria::commands::Commands;
use serde_json::{Value, json};
use std::{
    ffi::c_void,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
type Handle = *mut c_void;
#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
    fn TerminateProcess(handle: Handle, code: u32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
}
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let p =
            std::env::temp_dir().join(format!("scoria-windows-command-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(p.join("private")).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct OwnedProcess(usize);
impl OwnedProcess {
    fn open(pid: u32) -> Self {
        let handle = unsafe { OpenProcess(0x00100001, 0, pid) };
        assert!(
            !handle.is_null(),
            "Open owned fixture process: {}",
            std::io::Error::last_os_error()
        );
        Self(handle as usize)
    }
    fn active(&self) -> bool {
        unsafe { WaitForSingleObject(self.0 as Handle, 0) == 258 }
    }
    fn dead(&self) {
        assert_eq!(
            unsafe { WaitForSingleObject(self.0 as Handle, 3000) },
            0,
            "owned child was not terminated"
        );
    }
}
impl Drop for OwnedProcess {
    fn drop(&mut self) {
        if self.active() {
            unsafe { TerminateProcess(self.0 as Handle, 1) };
        }
        unsafe {
            WaitForSingleObject(self.0 as Handle, 3000);
            CloseHandle(self.0 as Handle);
        }
    }
}
async fn child(path: PathBuf) -> OwnedProcess {
    let start = Instant::now();
    loop {
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(pid) = text.trim_start_matches('\u{feff}').trim().parse()
        {
            return OwnedProcess::open(pid);
        }
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "owned PowerShell child did not start"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
async fn shell(manager: &Commands, temp: &Temp, command: &str, cancel: &AtomicBool) -> Value {
    manager
        .execute(
            "run_powershell",
            &json!({"command":command,"timeout":20}),
            &temp.0,
            &temp.0.join("private"),
            true,
            cancel,
        )
        .await
        .unwrap()
}
const SPAWN: &str = "$p = Start-Process -FilePath powershell.exe -WindowStyle Hidden -PassThru -ArgumentList '-NoLogo','-NoProfile','-NonInteractive','-Command','Start-Sleep -Seconds 60'; Set-Content -LiteralPath child.pid -Value $p.Id -Encoding UTF8";
#[tokio::test]
async fn powershell_is_utf8_noninteractive_and_returns_native_exit_status() {
    let temp = Temp::new();
    let manager = Commands::default();
    let cancel = AtomicBool::new(false);
    let result = shell(
        &manager,
        &temp,
        "Write-Output 'Owned UTF-8 café 😀'; Write-Error 'Owned stderr'; exit 7",
        &cancel,
    )
    .await;
    assert_eq!(result["code"], 7);
    let output = result["output"].as_str().unwrap();
    assert!(output.contains("café 😀"), "{result}");
    assert!(output.contains("Owned stderr"), "{result}");
    let result = shell(&manager, &temp, "Read-Host 'Never wait for input'", &cancel).await;
    assert_eq!(result["code"], 1);
    assert_eq!(result["timedOut"], false);
}
#[tokio::test]
async fn windows_job_cancellation_and_active_shutdown_clean_only_owned_descendants() {
    for shutdown in [false, true] {
        let temp = Temp::new();
        let manager = Commands::default();
        let cancel = AtomicBool::new(false);
        let command = format!("{SPAWN}; Wait-Process -Id $p.Id");
        let execution = shell(&manager, &temp, &command, &cancel);
        let stop = async {
            let process = child(temp.0.join("child.pid")).await;
            assert!(process.active());
            if shutdown {
                manager.shutdown().await;
            } else {
                cancel.store(true, Ordering::Release);
            }
            process
        };
        let (result, process) = tokio::join!(execution, stop);
        assert_eq!(result["cancelled"], true);
        process.dead();
    }
}
#[tokio::test]
async fn completed_windows_background_process_survives_normal_exit_and_shutdown() {
    let temp = Temp::new();
    let manager = Commands::default();
    let cancel = AtomicBool::new(false);
    let execution = shell(&manager, &temp, SPAWN, &cancel);
    let observe = child(temp.0.join("child.pid"));
    let (result, process) = tokio::join!(execution, observe);
    assert_eq!(result["code"], 0, "{result}");
    assert!(process.active());
    manager.shutdown().await;
    assert!(
        process.active(),
        "normally completed source background child was killed"
    );
    // This exact owned process handle is explicitly terminated by its fixture guard.
}
