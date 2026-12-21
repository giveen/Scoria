//! Native port of the Source release updater (`desktop/update.js`).
//!
//! Source checks GitHub's releases API for the newest published, non-draft semantic
//! version for this platform and verifies the downloaded file against the SHA-256
//! digest GitHub publishes for that asset. It has no signing key or detached
//! signature contract. This module keeps that exact trust model: Linux only opens
//! the release page, while Windows/macOS stage and verify a file before a caller
//! may offer an explicit install action. Assets or releases that declare signature
//! metadata are skipped because this build has no verifier for them; unverified
//! metadata is never treated as proof.
use crate::localization::js_truthy;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub const RELEASES_URL: &str = "https://api.github.com/repos/giveen/Scoria/releases?per_page=5";
pub const DOWNLOADS_PREFIX: &str = "https://github.com/giveen/Scoria/releases/download/";
pub const PAGES_PREFIX: &str = "https://github.com/giveen/Scoria/releases/";
/// Match Source's cadence constants for callers that schedule checks.
pub const FIRST_CHECK_DELAY: Duration = Duration::from_secs(30);
pub const CHECK_INTERVAL: Duration = Duration::from_secs(3 * 60 * 60);
pub const WAIT_INTERVAL: Duration = Duration::from_secs(2);
/// Defensive bounds not present in Source. A GitHub releases response and an
/// update payload should never need more than these sizes.
pub const MAX_MANIFEST_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_UPDATE_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub version: String,
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub page: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    None,
    Down,
    Ready,
    After,
    Going,
}
impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Down => "down",
            Self::Ready => "ready",
            Self::After => "after",
            Self::Going => "going",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdateView {
    pub phase: Phase,
    pub version: Option<String>,
    pub platform: Option<String>,
    pub share: f64,
}
impl UpdateView {
    pub fn none() -> Self {
        Self {
            phase: Phase::None,
            version: None,
            platform: None,
            share: 0.,
        }
    }
    pub fn with_offer(phase: Phase, offer: &Offer, platform: &str, share: f64) -> Self {
        Self {
            phase,
            version: Some(offer.version.clone()),
            platform: Some(platform.to_owned()),
            share: if phase == Phase::Down {
                share.clamp(0., 1.)
            } else {
                1.
            },
        }
    }
    /// Source `view()` JSON shape: `{phase}` alone for none, otherwise
    /// `{phase, version, platform, share}`.
    pub fn json(&self) -> Value {
        if self.phase == Phase::None {
            return json!({"phase": "none"});
        }
        let share = if self.phase == Phase::Down {
            self.share.clamp(0., 1.)
        } else {
            1.
        };
        let share = if share == share.trunc() {
            json!(share as u64)
        } else {
            json!(share)
        };
        json!({
            "phase": self.phase.as_str(),
            "version": self.version.clone(),
            "platform": self.platform.clone(),
            "share": share,
        })
    }
}

/// The transport boundary exists so tests never contact GitHub. The production
/// implementation uses blocking rustls HTTP with bounded reads and redirects.
pub trait Transport: Send + Sync {
    fn fetch_json(&self, url: &str) -> Result<Value>;
    fn fetch_file(&self, url: &str, write: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()>;
}

pub struct HttpTransport {
    client: reqwest::blocking::Client,
    user_agent: String,
}
impl HttpTransport {
    pub fn new(version: &str) -> Result<Self> {
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::limited(5))
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(600))
            .build()
            .context("Could not create update HTTP client")?;
        Ok(Self {
            client,
            user_agent: format!("OpenGhost/{version}"),
        })
    }
}
impl Transport for HttpTransport {
    fn fetch_json(&self, url: &str) -> Result<Value> {
        let response = self
            .client
            .get(url)
            .header("User-Agent", &self.user_agent)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28")
            .send()
            .context("GitHub request failed")?;
        let status = response.status();
        if !status.is_success() {
            bail!("GitHub answered {}", status.as_u16());
        }
        let mut body = Vec::new();
        response
            .take(MAX_MANIFEST_BYTES as u64 + 1)
            .read_to_end(&mut body)
            .context("Could not read GitHub release manifest")?;
        if body.len() > MAX_MANIFEST_BYTES {
            bail!("GitHub release manifest exceeds {MAX_MANIFEST_BYTES} bytes");
        }
        serde_json::from_slice(&body).context("GitHub answered invalid JSON")
    }
    fn fetch_file(&self, url: &str, write: &mut dyn FnMut(&[u8]) -> Result<()>) -> Result<()> {
        let mut response = self
            .client
            .get(url)
            .header("User-Agent", &self.user_agent)
            .send()
            .context("Update download request failed")?;
        let status = response.status();
        if !status.is_success() {
            bail!("the file answered {}", status.as_u16());
        }
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let count = response
                .read(&mut buffer)
                .context("Could not read update download")?;
            if count == 0 {
                break;
            }
            write(&buffer[..count])?;
        }
        Ok(())
    }
}

pub fn platform() -> String {
    match std::env::consts::OS {
        "windows" => "win32".into(),
        "macos" => "darwin".into(),
        other => other.into(),
    }
}

/// Source's update directory is the platform temp/local-app-data folder. Native
/// keeps a per-user cache directory instead of a predictable shared temp path.
pub fn update_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("Scoria Updates");
        }
    }
    dirs::cache_dir()
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("scoria-updates")
}

fn parse_js_int(part: &str) -> i64 {
    let trimmed = part.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let (sign, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1i64, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() {
        return 0;
    }
    digits
        .parse::<i64>()
        .map(|n| n.saturating_mul(sign))
        .unwrap_or(0)
}

/// Source `parts(version)`: strip one leading `v`, split on `.`, `+`, `-`,
/// take three parts and parse with JavaScript `parseInt(..., 10) || 0`.
pub fn version_parts(version: &str) -> [i64; 3] {
    let stripped = version
        .strip_prefix('v')
        .or_else(|| version.strip_prefix('V'))
        .unwrap_or(version);
    let mut parts = stripped.split(['.', '+', '-']);
    [
        parts.next().map(parse_js_int).unwrap_or(0),
        parts.next().map(parse_js_int).unwrap_or(0),
        parts.next().map(parse_js_int).unwrap_or(0),
    ]
}

/// Source `newer(a, b)`.
pub fn newer(a: &str, b: &str) -> bool {
    let x = version_parts(a);
    let y = version_parts(b);
    for index in 0..3 {
        if x[index] != y[index] {
            return x[index] > y[index];
        }
    }
    false
}

fn is_semver(version: &str) -> bool {
    let mut parts = version.split('.');
    let valid = (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
    });
    valid && parts.next().is_none()
}

fn string_or_empty(value: &Value) -> String {
    if js_truthy(value) {
        crate::localization::js_string(value)
    } else {
        String::new()
    }
}

fn numberish(value: Option<&Value>) -> f64 {
    match value {
        None | Some(Value::Null) => 0.,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(0.),
        Some(Value::String(text)) => text.trim().parse().unwrap_or(0.),
        Some(Value::Bool(flag)) => {
            if *flag {
                1.
            } else {
                0.
            }
        }
        Some(Value::Array(array)) if array.is_empty() => 0.,
        Some(Value::Array(array)) if array.len() == 1 => numberish(array.first()),
        _ => 0.,
    }
}

fn safe_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
        && name != "."
        && name != ".."
}

fn asset_matches(platform: &str, name: &str) -> bool {
    match platform {
        "win32" => name.ends_with("-Setup.exe"),
        "darwin" => name.ends_with("-mac.dmg"),
        "linux" => name.ends_with("-linux.tar.gz"),
        _ => false,
    }
}

fn digest_sha256(value: Option<&Value>) -> String {
    let Some(text) = value.and_then(Value::as_str) else {
        return String::new();
    };
    let bytes = text.as_bytes();
    if bytes.len() == 71
        && bytes[..7].eq_ignore_ascii_case(b"sha256:")
        && bytes[7..].iter().all(u8::is_ascii_hexdigit)
    {
        text[7..].to_ascii_lowercase()
    } else {
        String::new()
    }
}

fn has_signature_metadata(value: &Value) -> bool {
    ["signature", "signatures"]
        .into_iter()
        .any(|key| match value.get(key) {
            None | Some(Value::Null) | Some(Value::Bool(false)) => false,
            Some(Value::String(text)) => !text.is_empty(),
            Some(Value::Array(items)) => !items.is_empty(),
            Some(Value::Object(items)) => !items.is_empty(),
            Some(Value::Number(_)) | Some(Value::Bool(true)) => true,
        })
}

/// Source `pick(releases, platform, current)`. The manifest may be GitHub's
/// releases array or an object wrapping that array in `releases`.
pub fn pick_release(manifest: &Value, platform: &str, current: &str) -> Option<Offer> {
    let releases = match manifest {
        Value::Array(releases) => releases,
        Value::Object(object) => object.get("releases")?.as_array()?,
        _ => return None,
    };
    let mut best: Option<Offer> = None;
    for release_value in releases {
        let Some(release) = release_value.as_object() else {
            continue;
        };
        if release.get("draft").is_some_and(js_truthy) {
            continue;
        }
        let raw_version = release
            .get("tag_name")
            .map(string_or_empty)
            .unwrap_or_default();
        let version = raw_version
            .strip_prefix('v')
            .or_else(|| raw_version.strip_prefix('V'))
            .unwrap_or(&raw_version)
            .to_owned();
        if !is_semver(&version) || !newer(&version, current) {
            continue;
        }
        if best
            .as_ref()
            .is_some_and(|best| !newer(&version, &best.version))
        {
            continue;
        }
        let page = release
            .get("html_url")
            .map(string_or_empty)
            .unwrap_or_default();
        if !page.starts_with(PAGES_PREFIX) {
            continue;
        }
        if has_signature_metadata(release_value) {
            continue;
        }
        let Some(asset) = release
            .get("assets")
            .and_then(Value::as_array)
            .and_then(|assets| {
                assets.iter().find(|asset| {
                    let Some(asset) = asset.as_object() else {
                        return false;
                    };
                    let name = asset.get("name").map(string_or_empty).unwrap_or_default();
                    asset_matches(platform, &name)
                        && asset.get("state").and_then(Value::as_str) == Some("uploaded")
                })
            })
        else {
            continue;
        };
        if has_signature_metadata(asset) {
            continue;
        }
        let name = asset.get("name").map(string_or_empty).unwrap_or_default();
        let url = asset
            .get("browser_download_url")
            .map(string_or_empty)
            .unwrap_or_default();
        let sha256 = digest_sha256(asset.get("digest"));
        if platform != "linux"
            && (sha256.is_empty() || !url.starts_with(DOWNLOADS_PREFIX) || !safe_asset_name(&name))
        {
            continue;
        }
        let size = numberish(asset.get("size"));
        best = Some(Offer {
            version,
            name,
            url,
            size: if size.is_finite() && size > 0. {
                size as u64
            } else {
                0
            },
            sha256,
            page,
        });
    }
    best
}

pub fn fetch_releases(transport: &dyn Transport) -> Result<Value> {
    transport.fetch_json(RELEASES_URL)
}

pub fn check_for_update(
    transport: &dyn Transport,
    platform: &str,
    current: &str,
) -> Result<Option<Offer>> {
    let manifest = fetch_releases(transport)?;
    Ok(pick_release(&manifest, platform, current))
}

pub fn file_sha256(path: &Path) -> Result<String> {
    let metadata = fs::symlink_metadata(path).context("Could not inspect update file")?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        bail!("Update file is not a regular file");
    }
    let mut file = fs::File::open(path).context("Could not read update file")?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn ensure_update_directory(dir: &Path) -> Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) => {
            if metadata.file_type().is_symlink() || !metadata.is_dir() {
                bail!("Update directory must be a real directory");
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            fs::create_dir_all(dir).context("Could not create update directory")?;
        }
        Err(error) => return Err(error).context("Could not inspect update directory"),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn remove_path(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !metadata.file_type().is_symlink() => {
            fs::remove_dir_all(path).with_context(|| format!("Could not remove {}", path.display()))
        }
        Ok(_) => {
            fs::remove_file(path).with_context(|| format!("Could not remove {}", path.display()))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error).with_context(|| format!("Could not inspect {}", path.display())),
    }
}

fn cleanup_other_entries(dir: &Path, keep: &str) -> Result<()> {
    for entry in fs::read_dir(dir).context("Could not list update directory")? {
        let entry = entry?;
        if entry.file_name().to_string_lossy() != keep {
            remove_path(&entry.path())?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Staged {
    pub path: PathBuf,
    pub offer: Offer,
    pub reused: bool,
}

pub fn stage_update(
    offer: &Offer,
    dir: &Path,
    transport: &dyn Transport,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Staged> {
    stage_update_limited(offer, dir, transport, cancel, MAX_UPDATE_BYTES, on_progress)
}

pub fn stage_update_limited(
    offer: &Offer,
    dir: &Path,
    transport: &dyn Transport,
    cancel: &AtomicBool,
    max_bytes: u64,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<Staged> {
    if !safe_asset_name(&offer.name) {
        bail!("Update file name is not safe");
    }
    if !valid_sha256(&offer.sha256) {
        bail!("Update has no valid SHA-256 digest");
    }
    if offer.size > max_bytes {
        bail!("the file exceeds the update size limit");
    }
    if cancel.load(Ordering::Acquire) {
        bail!("update download cancelled");
    }
    ensure_update_directory(dir)?;
    cleanup_other_entries(dir, &offer.name)?;
    let target = dir.join(&offer.name);
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_file() && !metadata.file_type().is_symlink() => {
            if file_sha256(&target)? == offer.sha256.to_ascii_lowercase() {
                return Ok(Staged {
                    path: target,
                    offer: offer.clone(),
                    reused: true,
                });
            }
            remove_path(&target)?;
        }
        Ok(_) => remove_path(&target)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("Could not inspect {}", target.display()));
        }
    }
    let part = target.with_file_name(format!("{}.part", offer.name));
    remove_path(&part)?;
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&part)
        .context("Could not create temporary update file")?;
    let mut hash = Sha256::new();
    let mut got = 0u64;
    let mut last_percent = 0u64;
    on_progress(0, offer.size);
    let fetch = transport.fetch_file(&offer.url, &mut |chunk| {
        if cancel.load(Ordering::Acquire) {
            bail!("update download cancelled");
        }
        got = got
            .checked_add(chunk.len() as u64)
            .ok_or_else(|| anyhow!("update download is too large"))?;
        if got > max_bytes {
            bail!("the file exceeds the update size limit");
        }
        hash.update(chunk);
        file.write_all(chunk)?;
        let percent = if offer.size > 0 {
            (got.min(offer.size) as f64 / offer.size as f64 * 100.).floor() as u64
        } else {
            0
        };
        if percent != last_percent {
            last_percent = percent;
            on_progress(got, offer.size);
        }
        Ok(())
    });
    if let Err(error) = fetch {
        drop(file);
        let _ = remove_path(&part);
        return Err(error);
    }
    if let Err(error) = file.sync_all() {
        drop(file);
        let _ = remove_path(&part);
        return Err(error).context("Could not flush update file");
    }
    drop(file);
    let actual = format!("{:x}", hash.finalize());
    if actual != offer.sha256.to_ascii_lowercase() {
        let _ = remove_path(&part);
        bail!("the file does not match its sum");
    }
    if let Err(error) = fs::rename(&part, &target) {
        let _ = remove_path(&part);
        return Err(error).context("Could not keep downloaded update");
    }
    Ok(Staged {
        path: target,
        offer: offer.clone(),
        reused: false,
    })
}

pub fn verify_staged(offer: &Offer, dir: &Path) -> Result<PathBuf> {
    if !safe_asset_name(&offer.name) || !valid_sha256(&offer.sha256) {
        bail!("Update offer is not valid");
    }
    let path = dir.join(&offer.name);
    let metadata = fs::symlink_metadata(&path).context("the update file is missing")?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        bail!("the update file is not a regular file");
    }
    if file_sha256(&path)? != offer.sha256.to_ascii_lowercase() {
        bail!("the file has changed since it came");
    }
    Ok(path)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallPlan {
    AfterAgent,
    Browse { page: String },
    Run { path: PathBuf, args: Vec<String> },
    Open { path: PathBuf },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    Ready,
    Going,
    AfterAgent,
}

/// Verify the staged file and decide what the platform install step would do.
/// Linux never downloads: pressing install opens the release page. Windows and
/// macOS re-check the SHA-256 immediately before returning an action.
pub fn prepare_install(
    platform: &str,
    offer: &Offer,
    dir: &Path,
    busy: bool,
) -> Result<InstallPlan> {
    if busy {
        return Ok(InstallPlan::AfterAgent);
    }
    match platform {
        "linux" => {
            if !offer.page.starts_with(PAGES_PREFIX) {
                bail!("Update release page is not trusted");
            }
            Ok(InstallPlan::Browse {
                page: offer.page.clone(),
            })
        }
        "win32" | "darwin" => match verify_staged(offer, dir) {
            Ok(path) => {
                if platform == "win32" {
                    Ok(InstallPlan::Run {
                        path,
                        args: vec!["--updated".into(), "--force-run".into()],
                    })
                } else {
                    Ok(InstallPlan::Open { path })
                }
            }
            Err(error) => {
                let _ = remove_path(&dir.join(&offer.name));
                Err(error)
            }
        },
        _ => bail!("This platform has no update install action"),
    }
}

pub trait InstallHost {
    fn run_file(&mut self, path: &Path, args: &[&str]) -> Result<()>;
    fn open_file(&mut self, path: &Path) -> std::result::Result<(), String>;
    fn browse(&mut self, url: &str);
    fn quit(&mut self);
}

pub fn complete_install(plan: &InstallPlan, host: &mut dyn InstallHost) -> Result<InstallOutcome> {
    match plan {
        InstallPlan::AfterAgent => Ok(InstallOutcome::AfterAgent),
        InstallPlan::Browse { page } => {
            host.browse(page);
            Ok(InstallOutcome::Ready)
        }
        InstallPlan::Run { path, args } => {
            let borrowed: Vec<&str> = args.iter().map(String::as_str).collect();
            if let Err(error) = host.run_file(path, &borrowed) {
                let _ = remove_path(path);
                return Err(error);
            }
            host.quit();
            Ok(InstallOutcome::Going)
        }
        InstallPlan::Open { path } => {
            if let Err(error) = host.open_file(path) {
                let _ = remove_path(path);
                bail!(error);
            }
            host.quit();
            Ok(InstallOutcome::Going)
        }
    }
}
