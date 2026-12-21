//! Native updater protocol, verification, staging and install planning.
//! All transport is an in-process fake; no test contacts GitHub or any network.
use anyhow::{Result, bail};
use scoria::updater::{
    InstallHost, InstallOutcome, InstallPlan, Offer, Phase, RELEASES_URL, Transport, UpdateView,
    check_for_update, complete_install, newer, pick_release, prepare_install, stage_update,
    stage_update_limited,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const PAGE: &str = "https://github.com/giveen/Scoria/releases/tag/v9.9.9";
const DOWNLOAD: &str = "https://github.com/giveen/Scoria/releases/download/v9.9.9/";

fn temp_dir(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("scoria-updater-{name}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn asset(name: &str, bytes: &[u8]) -> Value {
    json!({
        "name": name,
        "size": bytes.len(),
        "state": "uploaded",
        "digest": format!("sha256:{}", sha(bytes)),
        "browser_download_url": format!("{DOWNLOAD}{name}"),
    })
}

fn release(version: &str, assets: Vec<Value>) -> Value {
    json!({
        "tag_name": format!("v{version}"),
        "draft": false,
        "prerelease": true,
        "html_url": format!("https://github.com/giveen/Scoria/releases/tag/v{version}"),
        "assets": assets,
    })
}

fn fixture_offer(bytes: &[u8], platform: &str) -> Offer {
    let name = match platform {
        "win32" => "Scoria-9.9.9-Setup.exe",
        "darwin" => "Scoria-9.9.9-mac.dmg",
        _ => "Scoria-9.9.9-linux.tar.gz",
    };
    Offer {
        version: "9.9.9".into(),
        name: name.into(),
        url: format!("{DOWNLOAD}{name}"),
        size: bytes.len() as u64,
        sha256: sha(bytes),
        page: PAGE.into(),
    }
}

struct FakeTransport {
    manifest: Result<Value, String>,
    files: BTreeMap<String, Vec<u8>>,
    chunk: usize,
    fetched_manifest: Mutex<Vec<String>>,
    fetched_files: Mutex<Vec<String>>,
}
impl FakeTransport {
    fn new(manifest: Value, files: BTreeMap<String, Vec<u8>>) -> Self {
        Self {
            manifest: Ok(manifest),
            files,
            chunk: 1024,
            fetched_manifest: Mutex::new(Vec::new()),
            fetched_files: Mutex::new(Vec::new()),
        }
    }
    fn error(message: &str) -> Self {
        Self {
            manifest: Err(message.into()),
            files: BTreeMap::new(),
            chunk: 1024,
            fetched_manifest: Mutex::new(Vec::new()),
            fetched_files: Mutex::new(Vec::new()),
        }
    }
    fn file_calls(&self) -> usize {
        self.fetched_files.lock().unwrap().len()
    }
}
impl Transport for FakeTransport {
    fn fetch_json(&self, url: &str) -> Result<Value> {
        self.fetched_manifest.lock().unwrap().push(url.into());
        match &self.manifest {
            Ok(value) => Ok(value.clone()),
            Err(error) => bail!(error.clone()),
        }
    }
    fn fetch_file(&self, url: &str, write: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        self.fetched_files.lock().unwrap().push(url.into());
        let bytes = self
            .files
            .get(url)
            .ok_or_else(|| anyhow::anyhow!("the file answered 404"))?;
        for chunk in bytes.chunks(self.chunk) {
            write(chunk)?;
        }
        Ok(())
    }
}

fn release_manifest(platform: &str, bytes: &[u8]) -> (Value, BTreeMap<String, Vec<u8>>) {
    let name = match platform {
        "win32" => "Scoria-9.9.9-Setup.exe",
        "darwin" => "Scoria-9.9.9-mac.dmg",
        _ => "Scoria-9.9.9-linux.tar.gz",
    };
    let file = asset(name, bytes);
    let url = file["browser_download_url"].as_str().unwrap().to_owned();
    let mut files = BTreeMap::new();
    files.insert(url, bytes.to_vec());
    (json!([release("9.9.9", vec![file])]), files)
}

#[test]
fn pick_and_newer_match_source_release_rules() {
    assert!(newer("1.4.10", "1.4.9"));
    assert!(newer("v1.5.0", "1.4.9"));
    assert!(!newer("1.4.9", "1.4.9"));
    assert!(!newer("1.4.8", "1.4.9"));
    let setup = vec![7u8; 32];
    let dmg = vec![9u8; 24];
    let list = json!([
        // Draft releases are ignored.
        {
            "tag_name": "v1.5.1", "draft": true,
            "html_url": "https://github.com/giveen/Scoria/releases/tag/v1.5.1",
            "assets": [asset("Scoria-1.5.1-Setup.exe", &setup)],
        },
        {
            "tag_name": "v1.5.0", "draft": false,
            "html_url": "https://github.com/giveen/Scoria/releases/tag/v1.5.0",
            "assets": [
                {
                    "name": "Scoria-1.5.0-linux.tar.gz", "state": "uploaded", "size": 5,
                    "browser_download_url": "https://github.com/giveen/Scoria/releases/download/v1.5.0/Scoria-1.5.0-linux.tar.gz",
                },
                {
                    "name": "Scoria-1.5.0-Setup.exe", "size": setup.len(), "state": "uploaded",
                    "digest": format!("sha256:{}", sha(&setup)),
                    "browser_download_url": "https://github.com/giveen/Scoria/releases/download/v1.5.0/Scoria-1.5.0-Setup.exe",
                },
                {
                    "name": "Scoria-1.5.0-mac.dmg", "size": dmg.len(), "state": "uploaded",
                    "digest": format!("sha256:{}", sha(&dmg)),
                    "browser_download_url": "https://github.com/giveen/Scoria/releases/download/v1.5.0/Scoria-1.5.0-mac.dmg",
                },
            ],
        },
        release("1.4.10", vec![asset("Scoria-1.4.10-Setup.exe", &setup)]),
        release("1.4.9", vec![asset("Scoria-1.4.9-Setup.exe", &setup)]),
    ]);
    assert_eq!(
        pick_release(&list, "win32", "1.4.9").unwrap().version,
        "1.5.0"
    );
    assert_eq!(
        pick_release(&list, "win32", "1.4.9").unwrap().name,
        "Scoria-1.5.0-Setup.exe"
    );
    assert_eq!(
        pick_release(&list, "darwin", "1.4.9").unwrap().name,
        "Scoria-1.5.0-mac.dmg"
    );
    assert_eq!(
        pick_release(&list, "linux", "1.4.9").unwrap().name,
        "Scoria-1.5.0-linux.tar.gz"
    );
    assert_eq!(pick_release(&list, "linux", "1.4.9").unwrap().sha256, "");
    assert!(pick_release(&list, "win32", "1.5.0").is_none());
    assert!(pick_release(&json!({"releases": list.clone()}), "win32", "1.4.9").is_some());
    assert!(pick_release(&Value::Null, "win32", "1.4.9").is_none());
    assert!(
        pick_release(
            &json!([null, {}, {"tag_name": "nightly"}]),
            "win32",
            "1.4.9"
        )
        .is_none()
    );
    assert!(pick_release(&list, "freebsd", "1.4.9").is_none());

    let bad = |change: Value| {
        let mut entry = asset("Scoria-1.5.0-Setup.exe", &setup);
        for (key, value) in change.as_object().unwrap() {
            entry[key] = value.clone();
        }
        pick_release(&json!([release("1.5.0", vec![entry])]), "win32", "1.4.9")
    };
    assert!(bad(json!({"state": "starter"})).is_none());
    assert!(bad(json!({"digest": null})).is_none());
    assert!(bad(json!({"digest": "md5:abc"})).is_none());
    assert!(
        bad(json!({"browser_download_url": "https://example.com/Scoria-1.5.0-Setup.exe"}))
            .is_none()
    );
    assert!(bad(json!({"name": "../Scoria-1.5.0-Setup.exe"})).is_none());
    // Unverifiable signature metadata is never trusted as proof.
    assert!(bad(json!({"signature": "ed25519:abcdef"})).is_none());
    assert!(bad(json!({"signature": ""})).is_some());
    let mut signed_release = release("1.5.0", vec![asset("Scoria-1.5.0-Setup.exe", &setup)]);
    signed_release["signature"] = json!("detached-signature");
    assert!(pick_release(&json!([signed_release]), "win32", "1.4.9").is_none());
    let foreign_page = json!([{
        "tag_name": "v1.5.0", "html_url": "https://example.com/x",
        "assets": [asset("Scoria-1.5.0-Setup.exe", &setup)],
    }]);
    assert!(pick_release(&foreign_page, "win32", "1.4.9").is_none());
}

#[test]
fn view_json_matches_source_phases() {
    let bytes = b"fixture update payload";
    let offer = fixture_offer(bytes, "win32");
    assert_eq!(UpdateView::none().json(), json!({"phase": "none"}));
    assert_eq!(
        UpdateView::with_offer(Phase::Ready, &offer, "win32", 0.).json(),
        json!({"phase":"ready","version":"9.9.9","platform":"win32","share":1})
    );
    assert_eq!(
        UpdateView::with_offer(Phase::Down, &offer, "win32", 0.5).json(),
        json!({"phase":"down","version":"9.9.9","platform":"win32","share":0.5})
    );
    assert_eq!(
        UpdateView::with_offer(Phase::After, &offer, "darwin", 0.).json(),
        json!({"phase":"after","version":"9.9.9","platform":"darwin","share":1})
    );
    assert_eq!(
        UpdateView::with_offer(Phase::Going, &offer, "win32", 0.).json(),
        json!({"phase":"going","version":"9.9.9","platform":"win32","share":1})
    );
}

#[test]
fn check_fetches_manifest_and_stage_reuses_clean_verified_file() {
    let root = temp_dir("stage");
    let bytes: Vec<u8> = (0..(300 * 1024 + 123)).map(|i| (i % 251) as u8).collect();
    let (manifest, files) = release_manifest("win32", &bytes);
    let transport = FakeTransport::new(manifest, files);
    let found = check_for_update(&transport, "win32", "1.4.9")
        .unwrap()
        .unwrap();
    assert_eq!(found.version, "9.9.9");
    assert_eq!(found.size, bytes.len() as u64);
    assert_eq!(
        transport.fetched_manifest.lock().unwrap().as_slice(),
        [RELEASES_URL]
    );
    assert_eq!(transport.file_calls(), 0);

    let dir = root.join("updates");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Old-1.4.8-Setup.exe"), b"old").unwrap();
    fs::write(dir.join("Old-1.4.8-Setup.exe.part"), b"old part").unwrap();
    let cancel = AtomicBool::new(false);
    let mut progress = Vec::new();
    let staged = stage_update(&found, &dir, &transport, &cancel, &mut |got, total| {
        progress.push((got, total));
    })
    .unwrap();
    assert!(!staged.reused);
    assert_eq!(fs::read(&staged.path).unwrap(), bytes);
    assert_eq!(sha(&bytes), found.sha256);
    let entries: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec![found.name.clone()]);
    assert_eq!(progress[0], (0, bytes.len() as u64));
    assert_eq!(
        progress.last().copied(),
        Some((bytes.len() as u64, bytes.len() as u64))
    );
    assert!(progress.len() > 3);
    assert!(progress.windows(2).all(|pair| pair[1].0 >= pair[0].0));
    assert_eq!(transport.file_calls(), 1);

    // A later start reuses a file that still matches its published sum.
    let reuse = FakeTransport::new(json!([release("9.9.9", vec![])]), BTreeMap::new());
    let mut no_progress = 0;
    let again = stage_update(&found, &dir, &reuse, &cancel, &mut |_, _| no_progress += 1).unwrap();
    assert!(again.reused);
    assert_eq!(no_progress, 0);
    assert_eq!(reuse.file_calls(), 0);
    assert!(prepare_install("win32", &found, &dir, false).is_ok());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn check_errors_and_newer_release_replacement_work() {
    let transport = FakeTransport::error("GitHub answered 403");
    let error = check_for_update(&transport, "win32", "1.4.9")
        .unwrap_err()
        .to_string();
    assert!(error.contains("403"));
    let empty = FakeTransport::new(
        json!({"message": "API rate limit exceeded"}),
        BTreeMap::new(),
    );
    assert!(
        check_for_update(&empty, "win32", "1.4.9")
            .unwrap()
            .is_none()
    );

    // A newer offer replaces the old staged file; unrelated entries are removed.
    let root = temp_dir("newer");
    let old_bytes = vec![1u8; 2048];
    let mut old = fixture_offer(&old_bytes, "win32");
    old.version = "9.9.8".into();
    old.name = "Scoria-9.9.8-Setup.exe".into();
    old.url = format!("{DOWNLOAD}{}", old.name);
    let old_manifest = json!([release("9.9.8", vec![asset(&old.name, &old_bytes)])]);
    let old_transport =
        FakeTransport::new(old_manifest, BTreeMap::from([(old.url.clone(), old_bytes)]));
    let cancel = AtomicBool::new(false);
    let staged = stage_update(&old, &root, &old_transport, &cancel, &mut |_, _| {}).unwrap();
    let next_bytes = vec![2u8; 4096];
    let (next_manifest, next_files) = release_manifest("win32", &next_bytes);
    let found = check_for_update(
        &FakeTransport::new(next_manifest, next_files.clone()),
        "win32",
        "1.4.9",
    )
    .unwrap()
    .unwrap();
    assert_eq!(found.version, "9.9.9");
    let next_transport = FakeTransport::new(json!([]), next_files);
    let next = stage_update(&found, &root, &next_transport, &cancel, &mut |_, _| {}).unwrap();
    assert!(!staged.path.exists());
    assert_eq!(fs::read(&next.path).unwrap(), next_bytes);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn stage_rejects_bad_sum_size_cancel_and_removes_partial_files() {
    let root = temp_dir("reject");
    let good = vec![3u8; 8192];
    let mut found = fixture_offer(&good, "win32");
    let dir = root.join("updates");

    // Mismatched payload is never kept, and partial files are removed.
    let bad = vec![4u8; 8192];
    let bad_transport = FakeTransport::new(json!([]), BTreeMap::from([(found.url.clone(), bad)]));
    let cancel = AtomicBool::new(false);
    let error = stage_update(&found, &dir, &bad_transport, &cancel, &mut |_, _| {})
        .unwrap_err()
        .to_string();
    assert!(error.contains("does not match its sum"), "{error}");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

    // Streaming bound stops an oversized response even when advertised size is zero.
    let mut unknown_size = found.clone();
    unknown_size.size = 0;
    let big_transport = FakeTransport::new(
        json!([]),
        BTreeMap::from([(found.url.clone(), vec![5u8; 64])]),
    );
    let error = stage_update_limited(
        &unknown_size,
        &dir,
        &big_transport,
        &cancel,
        32,
        &mut |_, _| {},
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("size limit"), "{error}");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    found.size = 100;
    let error = stage_update_limited(&found, &dir, &bad_transport, &cancel, 32, &mut |_, _| {})
        .unwrap_err()
        .to_string();
    assert!(error.contains("size limit"), "{error}");

    // Cancellation before and during fetch leaves no partial file.
    let cancel = AtomicBool::new(true);
    let error = stage_update(&found, &dir, &bad_transport, &cancel, &mut |_, _| {})
        .unwrap_err()
        .to_string();
    assert!(error.contains("cancelled"), "{error}");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    let cancel = AtomicBool::new(false);
    struct CancelAfterFirst {
        bytes: Vec<u8>,
        cancel: AtomicBool,
    }
    impl Transport for CancelAfterFirst {
        fn fetch_json(&self, _url: &str) -> Result<Value> {
            Ok(json!([]))
        }
        fn fetch_file(&self, _url: &str, write: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
            write(&self.bytes[..1024])?;
            self.cancel.store(true, Ordering::Release);
            write(&self.bytes[1024..])?;
            Ok(())
        }
    }
    let good_transport = CancelAfterFirst {
        bytes: good.clone(),
        cancel: AtomicBool::new(false),
    };
    let error = stage_update(
        &found,
        &dir,
        &good_transport,
        &good_transport.cancel,
        &mut |_, _| {},
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("cancelled"), "{error}");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);

    // Missing or malformed sums are refused before any download.
    let mut no_sum = found.clone();
    no_sum.sha256.clear();
    let error = stage_update(&no_sum, &dir, &bad_transport, &cancel, &mut |_, _| {})
        .unwrap_err()
        .to_string();
    assert!(error.contains("SHA-256"), "{error}");

    // Tampering after staging is caught and the bad file is removed.
    let bytes = vec![6u8; 4096];
    let staged_offer = fixture_offer(&bytes, "win32");
    let (manifest, files) = release_manifest("win32", &bytes);
    let transport = FakeTransport::new(manifest, files);
    let staged = stage_update(&staged_offer, &dir, &transport, &cancel, &mut |_, _| {}).unwrap();
    fs::write(&staged.path, vec![7u8; 4096]).unwrap();
    let error = prepare_install("win32", &staged_offer, &dir, false)
        .unwrap_err()
        .to_string();
    assert!(error.contains("changed since it came"), "{error}");
    assert!(!staged.path.exists());
    fs::remove_dir_all(root).unwrap();
}

#[derive(Default)]
struct MockHost {
    opened: Vec<String>,
    browsed: Vec<String>,
    ran: Vec<(PathBuf, Vec<String>)>,
    quit: usize,
    open_error: Option<String>,
    run_error: bool,
}
impl InstallHost for MockHost {
    fn run_file(&mut self, path: &Path, args: &[&str]) -> Result<()> {
        if self.run_error {
            bail!("installer failed to start");
        }
        self.ran.push((
            path.to_path_buf(),
            args.iter().map(|arg| arg.to_string()).collect(),
        ));
        Ok(())
    }
    fn open_file(&mut self, path: &Path) -> std::result::Result<(), String> {
        if let Some(error) = &self.open_error {
            return Err(error.clone());
        }
        self.opened.push(path.display().to_string());
        Ok(())
    }
    fn browse(&mut self, url: &str) {
        self.browsed.push(url.into());
    }
    fn quit(&mut self) {
        self.quit += 1;
    }
}

#[test]
fn install_prediction_and_actions_match_platform_contracts() {
    let root = temp_dir("install");
    let bytes = vec![8u8; 8192];
    let (manifest, files) = release_manifest("win32", &bytes);
    let offer = fixture_offer(&bytes, "win32");
    let transport = FakeTransport::new(manifest, files);
    let cancel = AtomicBool::new(false);
    let dir = root.join("updates");
    let staged = stage_update(&offer, &dir, &transport, &cancel, &mut |_, _| {}).unwrap();

    // Busy agents defer the install; nothing is run or quit.
    let mut host = MockHost::default();
    let plan = prepare_install("win32", &offer, &dir, true).unwrap();
    assert_eq!(plan, InstallPlan::AfterAgent);
    assert_eq!(
        complete_install(&plan, &mut host).unwrap(),
        InstallOutcome::AfterAgent
    );
    assert!(host.ran.is_empty() && host.quit == 0);

    // Windows runs the verified installer with the Source update arguments, then quits.
    let plan = prepare_install("win32", &offer, &dir, false).unwrap();
    assert_eq!(
        plan,
        InstallPlan::Run {
            path: staged.path.clone(),
            args: vec!["--updated".into(), "--force-run".into()],
        }
    );
    assert_eq!(
        complete_install(&plan, &mut host).unwrap(),
        InstallOutcome::Going
    );
    assert_eq!(host.ran.len(), 1);
    assert_eq!(host.ran[0].0, staged.path);
    assert_eq!(
        host.ran[0].1,
        vec!["--updated".to_string(), "--force-run".to_string()]
    );
    assert_eq!(host.quit, 1);

    // macOS opens the disk image; a failed open removes the file and does not quit.
    let (mac_manifest, mac_files) = release_manifest("darwin", &bytes);
    let mac_offer = fixture_offer(&bytes, "darwin");
    let mac_transport = FakeTransport::new(mac_manifest, mac_files);
    let mac_staged =
        stage_update(&mac_offer, &dir, &mac_transport, &cancel, &mut |_, _| {}).unwrap();
    let plan = prepare_install("darwin", &mac_offer, &dir, false).unwrap();
    assert_eq!(
        plan,
        InstallPlan::Open {
            path: mac_staged.path.clone()
        }
    );
    let mut mac_host = MockHost::default();
    assert_eq!(
        complete_install(&plan, &mut mac_host).unwrap(),
        InstallOutcome::Going
    );
    assert_eq!(mac_host.opened, vec![mac_staged.path.display().to_string()]);
    assert_eq!(mac_host.quit, 1);

    let (mac_manifest, mac_files) = release_manifest("darwin", &bytes);
    let mac_transport = FakeTransport::new(mac_manifest, mac_files);
    let mac_staged =
        stage_update(&mac_offer, &dir, &mac_transport, &cancel, &mut |_, _| {}).unwrap();
    let plan = prepare_install("darwin", &mac_offer, &dir, false).unwrap();
    let mut failing_host = MockHost {
        open_error: Some("Failed to open".into()),
        ..MockHost::default()
    };
    let error = complete_install(&plan, &mut failing_host)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Failed to open"));
    assert_eq!(failing_host.quit, 0);
    assert!(!mac_staged.path.exists());

    // Linux never downloads or installs: pressing install opens the release page.
    let linux_offer = fixture_offer(&bytes, "linux");
    let mut linux_host = MockHost::default();
    let plan = prepare_install("linux", &linux_offer, &dir, true).unwrap();
    assert_eq!(plan, InstallPlan::AfterAgent);
    let plan = prepare_install("linux", &linux_offer, &dir, false).unwrap();
    assert_eq!(plan, InstallPlan::Browse { page: PAGE.into() });
    assert_eq!(
        complete_install(&plan, &mut linux_host).unwrap(),
        InstallOutcome::Ready
    );
    assert_eq!(linux_host.browsed, vec![PAGE]);
    assert_eq!(linux_host.quit, 0);
    assert!(prepare_install("freebsd", &linux_offer, &dir, false).is_err());

    // A failed Windows start removes the staged file and does not quit.
    let (win_manifest, win_files) = release_manifest("win32", &bytes);
    let win_transport = FakeTransport::new(win_manifest, win_files);
    let win_staged = stage_update(&offer, &dir, &win_transport, &cancel, &mut |_, _| {}).unwrap();
    let plan = prepare_install("win32", &offer, &dir, false).unwrap();
    let mut failing_run = MockHost {
        run_error: true,
        ..MockHost::default()
    };
    let error = complete_install(&plan, &mut failing_run)
        .unwrap_err()
        .to_string();
    assert!(error.contains("installer failed"));
    assert_eq!(failing_run.quit, 0);
    assert!(!win_staged.path.exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn update_directory_symlink_is_refused() {
    let root = temp_dir("symlink");
    let bytes = vec![9u8; 1024];
    let offer = fixture_offer(&bytes, "win32");
    let transport = FakeTransport::new(json!([]), BTreeMap::from([(offer.url.clone(), bytes)]));
    #[cfg(unix)]
    {
        let target = root.join("real");
        fs::create_dir_all(&target).unwrap();
        let link = root.join("updates");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let cancel = AtomicBool::new(false);
        let error = stage_update(&offer, &link, &transport, &cancel, &mut |_, _| {})
            .unwrap_err()
            .to_string();
        assert!(error.contains("real directory"), "{error}");
    }
    #[cfg(not(unix))]
    let _ = (offer, transport);
    fs::remove_dir_all(root).unwrap();
}
