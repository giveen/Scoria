#[cfg(target_os = "linux")]
#[path = "../tests/support/logind.rs"]
mod logind;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let address = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("A private bus address is required"))?;
    let output = std::path::PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("An output report path is required"))?,
    );
    let (_connection, probe) = logind::serve(&address)?;
    println!("READY");
    loop {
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
