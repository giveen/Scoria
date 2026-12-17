use super::*;
#[cfg(unix)]
#[test]
fn cancelled_startup_reaps_only_owned_process_and_removes_private_profile() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    let root = std::env::temp_dir().join(format!(
        "scoria-proof-browser-test-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(root.join("project")).unwrap();
    fs::create_dir_all(root.join("private")).unwrap();
    let pidfile = root.join("pid");
    let executable = root.join("owned-browser");
    let script = format!(
        "#!/usr/bin/python3\nimport os,time\nopen({:?},'w').write(str(os.getpid()))\nwhile True:time.sleep(.01)\n",
        pidfile.to_string_lossy()
    );
    fs::write(&executable, script).unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let owner = cancel.clone();
    let marker = pidfile.clone();
    let canceller = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !marker.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        owner.store(true, Ordering::Release);
    });
    let profile = root.join("profile");
    let started = Instant::now();
    let result = glimpse(
        BrowserOptions {
            profile_dir: profile.clone(),
            executable: Some(executable),
            ..Default::default()
        },
        &root.join("project"),
        &root.join("private"),
        json!({"url":"http://localhost/"}),
        Control {
            cancel,
            deadline: Instant::now() + Duration::from_secs(5),
        },
    );
    canceller.join().unwrap();
    assert!(result.unwrap_err().to_string().contains("cancel"));
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(!profile.exists());
    let pid = fs::read_to_string(pidfile).unwrap().parse::<i32>().unwrap();
    assert_eq!(
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None),
        Err(nix::errno::Errno::ESRCH)
    );
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn refused_preview_does_not_launch_or_create_profile() {
    use std::sync::atomic::AtomicBool;
    let root = std::env::temp_dir().join(format!(
        "scoria-proof-browser-denied-{}",
        uuid::Uuid::new_v4()
    ));
    fs::create_dir_all(root.join("project")).unwrap();
    let profile = root.join("never-profile");
    let result = glimpse(
        BrowserOptions {
            profile_dir: profile.clone(),
            executable: Some(root.join("never-executable")),
            ..Default::default()
        },
        &root.join("project"),
        &root.join("private"),
        json!({"url":"http://127.0.0.2/"}),
        Control {
            cancel: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now() + Duration::from_secs(1),
        },
    )
    .unwrap();
    assert_eq!(result["ok"], false);
    assert!(!profile.exists());
    fs::remove_dir_all(root).unwrap();
}
