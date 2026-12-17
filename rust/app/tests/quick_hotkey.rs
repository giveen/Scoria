#![cfg(target_os = "linux")]
use scoria::quick_hotkey::{GlobalShortcut, same_binding};
use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
struct Display(Child, String);
impl Drop for Display {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn owned_x11_global_grab_dispatches_refuses_conflict_and_releases_on_drop() {
    let mut child = Command::new("Xvfb")
        .args([
            "-displayfd",
            "1",
            "-screen",
            "0",
            "1280x840x24",
            "-nolisten",
            "tcp",
            "-noreset",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut number = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut number)
        .unwrap();
    let display = Display(child, format!(":{}", number.trim()));
    let binding = GlobalShortcut::with_display(Some(&display.1), "Ctrl+Alt+K").unwrap();
    assert!(binding.available());
    assert!(GlobalShortcut::with_display(Some(&display.1), "Ctrl+Alt+K").is_err());
    assert!(same_binding("Control+Alt+K", "Ctrl+Option+K"));
    assert!(!same_binding("Ctrl+K", "Alt+K"));
    assert!(
        Command::new("xdotool")
            .args(["key", "--clearmodifiers", "ctrl+alt+k"])
            .env("DISPLAY", &display.1)
            .status()
            .unwrap()
            .success()
    );
    let until = Instant::now() + Duration::from_secs(3);
    while !binding.triggered() {
        assert!(
            Instant::now() < until,
            "Owned global shortcut was not delivered"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(binding);
    let replacement = GlobalShortcut::with_display(Some(&display.1), "Ctrl+Alt+K").unwrap();
    assert!(replacement.available());
    drop(replacement);
}
