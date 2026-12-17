#[cfg(target_os = "linux")]
#[path = "../tests/support/desktop_notifications.rs"]
mod desktop_notifications;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let address = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("Private bus address required"))?;
    let output = std::path::PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("Report path required"))?,
    );
    let control = std::path::PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("Control path required"))?,
    );
    let (connection, probe) = desktop_notifications::serve(&address)?;
    println!("READY");
    loop {
        if let Ok(data) = std::fs::read(&control)
            && let Ok(action) = serde_json::from_slice::<serde_json::Value>(&data)
        {
            if let Some(id) = action["id"].as_u64() {
                connection.emit_signal(
                    None::<&str>,
                    "/org/freedesktop/Notifications",
                    "org.freedesktop.Notifications",
                    "ActionInvoked",
                    &(id as u32, "default"),
                )?;
                connection.emit_signal(
                    None::<&str>,
                    "/org/freedesktop/Notifications",
                    "org.freedesktop.Notifications",
                    "NotificationClosed",
                    &(id as u32, 2u32),
                )?;
            }
            std::fs::remove_file(&control)?;
        }
        let temporary = output.with_extension("tmp");
        std::fs::write(&temporary, serde_json::to_vec_pretty(&probe.snapshot())?)?;
        std::fs::rename(temporary, &output)?;
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}
#[cfg(not(target_os = "linux"))]
fn main() {
    panic!("This isolated fixture is for Linux only");
}
