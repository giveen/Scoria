#![cfg(unix)]
use scoria::{
    antigravity,
    cli_rpc::{Connection, Framing},
    copilot,
    providers::ProviderConfig,
};
use serde_json::json;
use std::{
    fs,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::PathBuf,
    process::Command,
    sync::atomic::AtomicBool,
};

#[test]
fn fixture_admission_rejects_missing_outside_symlink_and_malformed_configs_before_spawn() {
    const ROOT: &str = "SCORIA_OWNED_CLI_ROOT";
    const CHILD: &str = "SCORIA_FIXTURE_GUARD_CASE";
    if std::env::var_os(CHILD).is_none() {
        let dir = std::env::temp_dir().join(format!("scoria-cli-guard-{}", uuid::Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let owned = dir.join("owned");
        fs::create_dir(&owned).unwrap();
        let output=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","fixture_admission_rejects_missing_outside_symlink_and_malformed_configs_before_spawn","--nocapture"])
            .env(ROOT,&owned).env(CHILD,&dir).env("COPILOT_CLI_PATH",dir.join("forbidden"))
            .env("AGY_CLI_PATH",dir.join("forbidden")).output().unwrap();
        fs::remove_dir_all(dir).unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let dir = PathBuf::from(std::env::var_os(CHILD).unwrap());
    let owned = PathBuf::from(std::env::var_os(ROOT).unwrap());
    let forbidden = dir.join("forbidden");
    let marker = dir.join("forbidden-launched");
    fs::write(
        &forbidden,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&forbidden, fs::Permissions::from_mode(0o700)).unwrap();
    let escape = owned.join("escape");
    symlink(&forbidden, &escape).unwrap();
    let inert = owned.join("not-executable");
    fs::write(&inert, b"fixture").unwrap();
    fs::set_permissions(&inert, fs::Permissions::from_mode(0o600)).unwrap();
    let cancel = AtomicBool::new(false);
    for bad in [
        String::new(),
        "copilot".into(),
        "/usr/bin/copilot".into(),
        forbidden.to_string_lossy().into_owned(),
        escape.to_string_lossy().into_owned(),
        inert.to_string_lossy().into_owned(),
        owned.to_string_lossy().into_owned(),
        owned.join("../forbidden").to_string_lossy().into_owned(),
    ] {
        assert!(copilot::find_cli(&bad).is_none(), "{bad}");
        assert!(antigravity::find_cli(&bad).is_none(), "{bad}");
        assert!(
            Connection::spawn(
                std::path::Path::new(&bad),
                &[],
                &[],
                "",
                Framing::ContentLength,
                &cancel
            )
            .is_err(),
            "{bad}"
        );
    }
    let malformed = json!({"id":"copilot","kind":"copilot","base_url":forbidden,"model":"fixture"});
    assert!(serde_json::from_value::<ProviderConfig>(malformed).is_err());
    let fallback = ProviderConfig::default();
    assert_eq!(
        copilot::status(&fallback, &cancel).unwrap()["code"],
        "copilot_cli_missing"
    );
    assert_eq!(
        antigravity::status(&fallback, &cancel).unwrap()["code"],
        "antigravity_cli_missing"
    );
    assert!(!marker.exists(), "A forbidden executable was launched");
    let cli = owned.join("copilot");
    fs::write(&cli, include_bytes!("support/copilot_fixture.py")).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(cli.with_extension("config.json"), b"{}").unwrap();
    assert_eq!(copilot::find_cli(cli.to_str().unwrap()), Some(cli.clone()));
    assert_eq!(
        antigravity::find_cli(cli.to_str().unwrap()),
        Some(cli.clone())
    );
    let config = ProviderConfig {
        id: "copilot".into(),
        name: "Owned CLI".into(),
        base_url: cli.to_string_lossy().into_owned(),
        kind: "copilot".into(),
        model: "gpt-fixture".into(),
        ..Default::default()
    };
    assert_eq!(
        copilot::status(&config, &cancel).unwrap()["login"],
        "fixture-user"
    );
    assert!(cli.with_extension("log.jsonl").is_file());
    assert!(!marker.exists());
}
