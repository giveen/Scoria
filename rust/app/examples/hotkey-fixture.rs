//! Holds an accelerator only on the caller's explicitly owned Xvfb display.
#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    use std::io::Write;
    let shortcut = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("A shortcut is required"))?;
    let _owned = scoria::quick_hotkey::GlobalShortcut::register(&shortcut)?;
    println!("READY");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("The owned X11 global shortcut fixture is only available on Linux");
}
