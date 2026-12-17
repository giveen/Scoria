//! Owned software-rendering integration fixture; no UI/profile/account reuse.
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
fn main() -> Result<()> {
    let mut input = String::new();
    std::io::stdin().take(65537).read_to_string(&mut input)?;
    anyhow::ensure!(input.len() <= 65536, "fixture request too large");
    let args: Value = serde_json::from_str(&input)?;
    let root = PathBuf::from(args["root"].as_str().context("owned root required")?);
    let root = std::fs::canonicalize(root)?;
    let workspace = root.join("project");
    let private = root.join("private");
    anyhow::ensure!(
        workspace.is_dir() && private.is_dir(),
        "fixture roots missing"
    );
    let profile = root.join("native-profile");
    let executable = args["executable"].as_str().map(PathBuf::from);
    let cancel = Arc::new(AtomicBool::new(false));
    let stopped = cancel.clone();
    let finished = Arc::new(AtomicBool::new(false));
    let done = finished.clone();
    let cancel_after = args["cancelMs"].as_u64();
    let timeout = args["timeoutMs"].as_u64().unwrap_or(20000);
    let result = std::thread::scope(|scope| {
        scope.spawn(move || {
            let started = Instant::now();
            while !done.load(Ordering::Acquire) {
                if cancel_after.is_some_and(|ms| started.elapsed() >= Duration::from_millis(ms)) {
                    stopped.store(true, Ordering::Release);
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let options = scoria::browser::BrowserOptions {
            profile_dir: profile.clone(),
            executable,
            width: 1440,
            height: 900,
            software_rendering: true,
            test_no_sandbox: args["noSandbox"] == true,
        };
        let result = scoria::browser::proof::glimpse(
            options,
            &workspace,
            &private,
            args["request"].clone(),
            scoria::proof_io::Control {
                cancel: cancel.clone(),
                deadline: Instant::now() + Duration::from_millis(timeout),
            },
        );
        finished.store(true, Ordering::Release);
        result
    });
    let result = match result {
        Ok(value) => json!({"result":value,"profileRemoved":!profile.exists()}),
        Err(error) => json!({"error":error.to_string(),"profileRemoved":!profile.exists()}),
    };
    std::io::stdout().write_all(serde_json::to_string(&result)?.as_bytes())?;
    Ok(())
}
