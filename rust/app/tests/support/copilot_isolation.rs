/// Original Copilot has one process-global authentication fingerprint. Keep
/// unrelated protocol fixtures in separate processes while preserving each
/// scenario's own concurrency and ordinary default Cargo test parallelism.
pub fn isolated(name: &str) -> bool {
    const CASE: &str = "SCORIA_COPILOT_PROTOCOL_CASE";
    if std::env::var(CASE).as_deref() == Ok(name) {
        return false;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CASE, name)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{name}:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    true
}
