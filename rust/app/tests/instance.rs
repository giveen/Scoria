use scoria::instance::{Instance, Launch};
use std::{
    fs,
    io::{Read, Write},
    net::TcpStream,
    path::PathBuf,
    process::{Child, Command},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-instance-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
struct Process(Child);
impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn wait(mut test: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !test() {
        assert!(
            Instant::now() < deadline,
            "Native instance fixture timed out"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn primary(profile: &Profile) -> Instance {
    match Instance::acquire(&profile.0).unwrap() {
        Launch::Primary(instance) => instance,
        Launch::Activated => panic!("Unexpected existing instance"),
    }
}
#[test]
fn fixture_process() {
    let Some(profile) = std::env::var_os("SCORIA_INSTANCE_TEST_PROFILE") else {
        return;
    };
    let profile = PathBuf::from(profile);
    let Launch::Primary(instance) = Instance::acquire(&profile).unwrap() else {
        panic!("Fixture must be the first launcher")
    };
    fs::write(profile.join("ready"), "").unwrap();
    wait(|| {
        if instance.activation().swap(false, Ordering::AcqRel) {
            fs::write(profile.join("activated"), "").unwrap();
        }
        profile.join("finish").exists()
    });
}
fn spawn_primary(profile: &Profile) -> Process {
    let process = Process(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "fixture_process", "--nocapture"])
            .env("SCORIA_INSTANCE_TEST_PROFILE", &profile.0)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait(|| profile.0.join("ready").exists());
    process
}
#[test]
fn another_process_activates_the_owner_and_clean_exit_releases_the_profile() {
    let profile = Profile::new();
    let mut process = spawn_primary(&profile);
    assert!(matches!(
        Instance::acquire(&profile.0).unwrap(),
        Launch::Activated
    ));
    wait(|| profile.0.join("activated").exists());
    fs::write(profile.0.join("finish"), "").unwrap();
    wait(|| process.0.try_wait().unwrap().is_some());
    assert!(process.0.wait().unwrap().success());
    assert!(!profile.0.join(".native-instance.json").exists());
    let _next = primary(&profile);
    let other = Profile::new();
    let _independent = primary(&other);
}
#[test]
fn a_crashed_process_releases_its_os_lock_and_stale_endpoint_is_replaced() {
    let profile = Profile::new();
    let mut process = spawn_primary(&profile);
    let before = fs::read(profile.0.join(".native-instance.json")).unwrap();
    process.0.kill().unwrap();
    process.0.wait().unwrap();
    let next = primary(&profile);
    assert_ne!(
        before,
        fs::read(profile.0.join(".native-instance.json")).unwrap()
    );
    assert!(!next.activation().load(Ordering::Acquire));
}
#[test]
fn untrusted_or_stalled_connections_cannot_activate_and_do_not_block_shutdown() {
    let profile = Profile::new();
    let instance = primary(&profile);
    let endpoint: serde_json::Value =
        serde_json::from_slice(&fs::read(profile.0.join(".native-instance.json")).unwrap())
            .unwrap();
    let port = endpoint["port"].as_u64().unwrap() as u16;
    let mut untrusted = TcpStream::connect(("127.0.0.1", port)).unwrap();
    untrusted
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    untrusted.write_all(&[b'0'; 32]).unwrap();
    assert_eq!(untrusted.read(&mut [0; 2]).unwrap(), 0);
    assert!(!instance.activation().load(Ordering::Acquire));
    let _stalled = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let start = Instant::now();
    drop(instance);
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(
        profile.0.join(".native-instance.lock").exists(),
        "Never unlink a locked inode"
    );
    assert!(!profile.0.join(".native-instance.json").exists());
}
#[cfg(unix)]
#[test]
fn a_symlink_lock_is_rejected_without_touching_its_target() {
    let profile = Profile::new();
    let target = profile.0.join("untouched");
    fs::write(&target, "sentinel").unwrap();
    std::os::unix::fs::symlink(&target, profile.0.join(".native-instance.lock")).unwrap();
    assert!(Instance::acquire(&profile.0).is_err());
    assert_eq!(fs::read_to_string(target).unwrap(), "sentinel");
}
