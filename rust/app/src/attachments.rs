//! Native attachment loading. JSON payloads keep the Electron AttachmentReader shape.
//! Converters run without a shell, with output, time, archive and image allocation limits.
use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{DynamicImage, GenericImageView, ImageFormat, ImageReader};
use quick_xml::{Reader, events::Event};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{Cursor, Read},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub const MAX_INPUT_BYTES: u64 = 20_000_000;
pub const MAX_TEXT_UNITS: usize = 400_000;
const MAX_PDF_BYTES: u64 = 256 * 1024 * 1024;
const MAX_IMAGE_PIXELS: u64 = 64 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 2560;
const MAX_IMAGE_URL_BYTES: usize = 6_000_000;
const MAX_XML_BYTES: usize = 20_000_000;
const MAX_PROCESS_STDERR: usize = 64 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentStatus {
    #[default]
    Ready,
    Partial,
    Unsupported,
    Error,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct FileInfo {
    pub ext: String,
    pub label: String,
    pub glyph: String,
    pub tone: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Picture {
    pub page: u32,
    pub url: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Payload {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub duration: f64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub poster: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u32>,
    #[serde(
        default,
        rename = "sampleRate",
        skip_serializing_if = "Option::is_none"
    )]
    pub sample_rate: Option<u32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub codec: String,
    #[serde(default)]
    pub pdf: bool,
    #[serde(default)]
    pub pages: u32,
    #[serde(default)]
    pub pictures: Vec<Picture>,
    #[serde(default)]
    pub seen: Vec<u32>,
    #[serde(default)]
    pub formulas: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Attachment {
    pub name: String,
    pub size: u64,
    pub path: String,
    pub info: FileInfo,
    pub image: bool,
    pub video: bool,
    pub url: String,
    pub note: String,
    pub width: u32,
    pub height: u32,
    pub payload: Payload,
    pub status: AttachmentStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<String, Value>,
}

#[derive(Clone, Debug)]
pub struct AttachmentReader {
    private_roots: Vec<PathBuf>,
    timeout: Duration,
    pictures: bool,
}

#[derive(Clone, Debug)]
pub struct FrameOptions {
    pub count: usize,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub times: Vec<f64>,
    pub side: u32,
}
impl Default for FrameOptions {
    fn default() -> Self {
        Self {
            count: 8,
            start: None,
            end: None,
            times: Vec::new(),
            side: 1280,
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct VideoFrame {
    pub time: f64,
    pub url: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct FrameResult {
    pub path: String,
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub audio: bool,
    pub frames: Vec<VideoFrame>,
    pub limited: bool,
}

impl AttachmentReader {
    /// Include the active `--profile` and Electron userData roots. Default installed roots are protected too.
    pub fn new(mut private_roots: Vec<PathBuf>) -> Self {
        if let Some(root) = dirs::data_local_dir() {
            private_roots.push(root.join("scoria-gpui"));
        }
        if let Some(root) = dirs::config_dir() {
            for name in ["Scoria", "scoria", "OpenGhost", "openghost"] {
                private_roots.push(root.join(name));
            }
        }
        if cfg!(target_os = "macos")
            && let Some(home) = dirs::home_dir()
        {
            for name in ["Scoria", "OpenGhost"] {
                private_roots.push(home.join("Library/Application Support").join(name));
            }
        }
        Self {
            private_roots,
            timeout: Duration::from_secs(45),
            pictures: true,
        }
    }
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout.max(Duration::from_millis(1));
        self
    }
    pub fn with_pdf_pictures(mut self, pictures: bool) -> Self {
        self.pictures = pictures;
        self
    }
    pub fn read_many(&self, paths: &[PathBuf]) -> Vec<Attachment> {
        paths.iter().map(|path| self.read(path)).collect()
    }
    pub(crate) fn read_picture(&self, path: &Path) -> Result<DynamicImage> {
        let path = self.checked_path(path)?;
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() {
            bail!("Only regular picture files can be imported");
        }
        ensure_size(metadata.len(), MAX_INPUT_BYTES, "Image")?;
        load_image(&read_limited(&path, MAX_INPUT_BYTES)?)
    }
    pub fn read(&self, path: &Path) -> Attachment {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "attachment".into());
        let mut item = Attachment {
            name: name.clone(),
            path: path.to_string_lossy().into_owned(),
            info: describe(&name, ""),
            payload: Payload {
                kind: "none".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let result = (|| -> Result<()> {
            let file = self.checked_path(path)?;
            let metadata = fs::metadata(&file).context("Cannot inspect this attachment")?;
            item.size = metadata.len();
            if !metadata.is_file() {
                bail!("Only regular files can be attached");
            }
            item.path = file.to_string_lossy().into_owned();
            item.payload.path = item.path.clone();
            let mut source = File::open(&file).context("Cannot open this attachment")?;
            let mut header = [0u8; 1024];
            let n = source.read(&mut header)?;
            let head = &header[..n];
            if let Some(mime) = sniff_image(head) {
                ensure_size(item.size, MAX_INPUT_BYTES, "Image")?;
                let bytes = read_limited(&file, MAX_INPUT_BYTES)?;
                item.payload = image_payload(&bytes, mime)?;
                item.info = describe(&name, mime);
                item.image = true;
            } else if is_image_extension(&item.info.ext) {
                ensure_size(item.size, MAX_INPUT_BYTES, "Image")?;
                let bytes = read_limited(&file, MAX_INPUT_BYTES)?;
                item.payload = image_payload(&bytes, "")?;
                item.image = true;
            } else if item.info.ext == "pdf" || head.windows(5).any(|w| w == b"%PDF-") {
                ensure_size(item.size, MAX_PDF_BYTES, "PDF")?;
                if !head.windows(5).any(|w| w == b"%PDF-") {
                    bail!("This file is not a PDF, whatever its name says");
                }
                item.info = describe(&name, "application/pdf");
                self.read_pdf(&file, &mut item)?;
            } else if matches!(item.info.glyph.as_str(), "video" | "audio") {
                self.read_media(&file, &mut item)?;
            } else {
                ensure_size(item.size, MAX_INPUT_BYTES, "Attachment")?;
                if is_office(&item.info.ext) {
                    let text = office_text(&file, &item.info.ext, self.timeout)?;
                    item.payload = text_payload(text, &item.path);
                    if item.payload.text.is_empty() {
                        item.status = AttachmentStatus::Partial;
                        item.warnings.push("This document contains no readable text; images and drawings were not extracted".into());
                    }
                } else {
                    let bytes = read_limited(&file, MAX_INPUT_BYTES)?;
                    if let Some(text) = decode_text(&bytes) {
                        item.payload = text_payload(text, &item.path);
                    } else {
                        item.status = AttachmentStatus::Unsupported;
                        item.error=Some("This binary format has no native text reader. The file path is retained.".into());
                    }
                }
            }
            item.width = item.payload.width;
            item.height = item.payload.height;
            item.url = if item.image {
                item.payload.url.clone()
            } else {
                item.payload.poster.clone()
            };
            item.video = item.payload.kind == "video" && !item.payload.poster.is_empty();
            if item.payload.truncated {
                item.status = AttachmentStatus::Partial;
                item.warnings.push(format!(
                    "Text was limited to {MAX_TEXT_UNITS} UTF-16 code units"
                ));
            }
            Ok(())
        })();
        if let Err(error) = result {
            item.status = AttachmentStatus::Error;
            item.error = Some(format!("{error:#}"));
            if item.payload.kind.is_empty() {
                item.payload.kind = "none".into();
            }
        }
        item
    }
    /// Bytes from a clipboard/drop with no local file. Documents/media are staged only in a disposable directory.
    pub fn read_bytes(&self, name: &str, bytes: &[u8]) -> Attachment {
        let safe = Path::new(name)
            .file_name()
            .and_then(OsStr::to_str)
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .unwrap_or("attachment");
        let result = (|| -> Result<Attachment> {
            ensure_size(bytes.len() as u64, MAX_INPUT_BYTES, "Attachment")?;
            let temporary = TempDir::new()?;
            let file = temporary.path.join(safe);
            fs::write(&file, bytes)?;
            let mut item = self.read(&file);
            // A temporary upload disappears after this call. Never advertise it as a usable agent path.
            item.name = safe.into();
            item.path.clear();
            item.payload.path.clear();
            Ok(item)
        })();
        result.unwrap_or_else(|error| Attachment {
            name: safe.into(),
            size: bytes.len() as u64,
            info: describe(safe, ""),
            status: AttachmentStatus::Error,
            error: Some(format!("{error:#}")),
            payload: Payload {
                kind: "none".into(),
                ..Default::default()
            },
            ..Default::default()
        })
    }
    fn checked_path(&self, path: &Path) -> Result<PathBuf> {
        let canonical =
            fs::canonicalize(path).context("Attachment does not exist or cannot be resolved")?;
        for root in &self.private_roots {
            let root = physical(root)?;
            if canonical.starts_with(&root) {
                bail!(
                    "Application profiles are private and cannot be attached, including from a selected project folder"
                );
            }
        }
        Ok(canonical)
    }
    fn read_pdf(&self, path: &Path, item: &mut Attachment) -> Result<()> {
        item.payload.pdf = true;
        let deadline = Instant::now() + self.timeout;
        let info = run(
            "pdfinfo",
            &[path.as_os_str().to_owned()],
            MAX_PROCESS_STDERR,
            remaining(deadline)?,
        )?;
        let info = String::from_utf8_lossy(&info);
        let pages = info
            .lines()
            .find_map(|l| {
                l.strip_prefix("Pages:")
                    .and_then(|s| s.trim().parse::<u32>().ok())
            })
            .context("PDF converter did not report a page count")?;
        item.payload.pages = pages;
        let output = run(
            "pdftotext",
            &[
                "-enc".into(),
                "UTF-8".into(),
                "-nopgbrk".into(),
                path.as_os_str().to_owned(),
                "-".into(),
            ],
            MAX_XML_BYTES,
            remaining(deadline)?,
        )?;
        let text = tidy(&String::from_utf8_lossy(&output));
        let mut payload = text_payload(text, &item.path);
        payload.pdf = true;
        payload.pages = pages;
        payload.formulas = mathy(&payload.text);
        if self.pictures && pages > 0 {
            match self.pdf_visuals(
                path,
                pages,
                payload.text.is_empty(),
                payload.formulas,
                deadline,
            ) {
                Ok((pictures, seen)) => {
                    payload.pictures = pictures;
                    payload.seen = seen;
                }
                Err(error) => {
                    item.status = AttachmentStatus::Partial;
                    item.warnings.push(format!(
                        "PDF text was read, but page pictures were incomplete: {error:#}"
                    ));
                }
            }
        }
        if payload.text.is_empty() {
            payload.kind = "none".into();
            if payload.pictures.is_empty() {
                item.status = AttachmentStatus::Partial;
                item.warnings.push("No PDF text or page pictures were extracted; this PDF may be scanned or protected".into());
            }
        }
        item.payload = payload;
        Ok(())
    }
    fn pdf_visuals(
        &self,
        path: &Path,
        pages: u32,
        no_text: bool,
        formulas: bool,
        deadline: Instant,
    ) -> Result<(Vec<Picture>, Vec<u32>)> {
        let temporary = TempDir::new()?;
        let prefix = temporary.path.join("page");
        let inspected = pages.min(400);
        run(
            "pdftoppm",
            &[
                "-f".into(),
                "1".into(),
                "-l".into(),
                inspected.to_string().into(),
                "-scale-to".into(),
                "160".into(),
                "-png".into(),
                path.as_os_str().to_owned(),
                prefix.as_os_str().to_owned(),
            ],
            1024,
            remaining(deadline)?,
        )?;
        let mut looks = Vec::new();
        for page in 1..=inspected {
            let digits = inspected.to_string().len();
            let file = temporary.path.join(format!("page-{page:0digits$}.png"));
            let fallback = temporary.path.join(format!("page-{page}.png"));
            let file = if file.exists() { file } else { fallback };
            if !file.exists() {
                continue;
            }
            let bytes = read_limited(&file, 2_000_000)?;
            looks.push((page, PageLook::new(&load_image(&bytes)?)));
        }
        let (filled, visual) = pictured(&looks);
        let mut chosen = if no_text {
            filled.into_iter().take(12).collect::<Vec<_>>()
        } else if formulas {
            filled
                .into_iter()
                .take(8)
                .chain(visual.iter().copied())
                .collect()
        } else {
            visual.iter().copied().take(8).collect()
        };
        chosen.sort_unstable();
        chosen.dedup();
        chosen.truncate(if no_text { 12 } else { 8 });
        let mut pictures = Vec::new();
        for page in chosen {
            pictures.push(self.pdf_page(path, page, deadline)?);
        }
        Ok((pictures, visual))
    }
    fn pdf_page(&self, path: &Path, page: u32, deadline: Instant) -> Result<Picture> {
        let bytes = run(
            "pdftoppm",
            &[
                "-f".into(),
                page.to_string().into(),
                "-l".into(),
                page.to_string().into(),
                "-singlefile".into(),
                "-scale-to".into(),
                "1400".into(),
                "-png".into(),
                path.as_os_str().to_owned(),
            ],
            12_000_000,
            remaining(deadline)?,
        )?;
        let image = load_image(&bytes)?;
        let (width, height) = image.dimensions();
        let bytes = encode_webp(&image)?;
        Ok(Picture {
            page,
            url: data_url("image/webp", &bytes),
            width,
            height,
        })
    }
    pub fn pdf_pages(&self, path: &Path, pages: &[u32]) -> Result<Vec<Picture>> {
        if pages.is_empty() || pages.len() > 6 || pages.contains(&0) {
            bail!("Choose one to six PDF pages, numbered from 1");
        }
        let path = self.checked_path(path)?;
        ensure_size(fs::metadata(&path)?.len(), MAX_PDF_BYTES, "PDF")?;
        let mut header = [0u8; 1024];
        let n = File::open(&path)?.read(&mut header)?;
        if !header[..n].windows(5).any(|w| w == b"%PDF-") {
            bail!("This file is not a PDF");
        }
        let deadline = Instant::now() + self.timeout;
        pages
            .iter()
            .map(|page| self.pdf_page(&path, *page, deadline))
            .collect()
    }
    fn read_media(&self, path: &Path, item: &mut Attachment) -> Result<()> {
        let deadline = Instant::now() + self.timeout;
        let metadata = media_metadata(path, remaining(deadline)?)?;
        let has_video = metadata.width > 0 && metadata.height > 0;
        item.payload = Payload {
            kind: if has_video { "video" } else { "audio" }.into(),
            path: item.path.clone(),
            duration: metadata.duration,
            width: metadata.width,
            height: metadata.height,
            audio: Some(metadata.audio),
            channels: metadata.channels,
            sample_rate: metadata.sample_rate,
            codec: metadata.codec,
            ..Default::default()
        };
        if has_video {
            let times = if metadata.duration > 0. {
                vec![
                    (metadata.duration * 0.25).min(1.),
                    metadata.duration * 0.33,
                    metadata.duration * 0.5,
                ]
            } else {
                vec![0.]
            };
            let mut kept = None;
            let mut failure = None;
            for time in times {
                match frame_at(path, time, 768, remaining(deadline)?) {
                    Ok(image) => {
                        let flat = flat_image(&image);
                        kept = Some(image);
                        if !flat {
                            break;
                        }
                    }
                    Err(error) => failure = Some(error),
                }
            }
            if let Some(image) = kept {
                item.payload.poster = data_url("image/webp", &encode_webp(&image)?);
            } else {
                item.status = AttachmentStatus::Partial;
                item.warnings.push(format!(
                    "Media metadata was read, but no poster frame could be decoded{}",
                    failure.map_or(String::new(), |e| format!(": {e:#}"))
                ));
            }
        } else {
            item.warnings
                .push("Audio metadata was read; no speech transcript was generated".into());
        }
        Ok(())
    }
    pub fn video_frames(&self, path: &Path, options: &FrameOptions) -> Result<FrameResult> {
        let path = self.checked_path(path)?;
        if !fs::metadata(&path)?.is_file() {
            bail!("Video input must be a regular file");
        }
        let deadline = Instant::now() + self.timeout;
        let metadata = media_metadata(&path, remaining(deadline)?)?;
        if metadata.width == 0 || metadata.height == 0 {
            bail!("This media has no video track, only sound");
        }
        let last = (metadata.duration - 0.01).max(0.);
        let mut times: Vec<_> = options
            .times
            .iter()
            .copied()
            .filter(|n| n.is_finite())
            .map(|n| n.clamp(0., last))
            .collect();
        let asked = if times.is_empty() {
            options.count.max(1)
        } else {
            times.len()
        };
        if times.is_empty() {
            let start = options
                .start
                .filter(|n| n.is_finite())
                .unwrap_or(0.)
                .clamp(0., metadata.duration);
            let end = options
                .end
                .filter(|n| n.is_finite())
                .unwrap_or(metadata.duration)
                .clamp(start, metadata.duration);
            let n = options.count.clamp(1, 24);
            times = if end - start < 0.001 {
                vec![start.min(last)]
            } else {
                (0..n)
                    .map(|k| (start + (k as f64 + 0.5) * (end - start) / n as f64).min(last))
                    .collect()
            };
        }
        times.sort_by(f64::total_cmp);
        times.dedup();
        times.truncate(24);
        let mut frames = Vec::new();
        for time in times {
            let image = frame_at(
                &path,
                time,
                options.side.clamp(16, 2560),
                remaining(deadline)?,
            )?;
            frames.push(VideoFrame {
                time,
                url: data_url("image/webp", &encode_webp(&image)?),
            });
        }
        Ok(FrameResult {
            path: path.to_string_lossy().into_owned(),
            duration: metadata.duration,
            width: metadata.width,
            height: metadata.height,
            audio: metadata.audio,
            frames,
            limited: asked > 24,
        })
    }
}

fn physical(path: &Path) -> Result<PathBuf> {
    let joined = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut clean = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            part => clean.push(part.as_os_str()),
        }
    }
    let mut parent = clean;
    let mut tail = Vec::new();
    loop {
        match fs::canonicalize(&parent) {
            Ok(mut p) => {
                for part in tail.iter().rev() {
                    p.push(part);
                }
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                tail.push(
                    parent
                        .file_name()
                        .context("Private profile root has no existing ancestor")?
                        .to_owned(),
                );
                if !parent.pop() {
                    bail!("Private profile root has no existing ancestor");
                }
            }
            Err(e) => return Err(e).context("Resolve private profile root"),
        }
    }
}
fn ensure_size(size: u64, max: u64, kind: &str) -> Result<()> {
    if size > max {
        bail!("{kind} exceeds the {max}-byte attachment limit");
    }
    Ok(())
}
fn read_limited(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    ensure_size(bytes.len() as u64, max, "Attachment")?;
    Ok(bytes)
}
fn remaining(deadline: Instant) -> Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        bail!("Attachment processing timed out");
    }
    Ok(left)
}
struct TempDir {
    path: PathBuf,
}
impl TempDir {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("scoria-attachment-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self { path })
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn pipe_reader(
    mut input: impl Read + Send + 'static,
    max: usize,
    overflow: Arc<AtomicBool>,
) -> mpsc::Receiver<std::io::Result<Vec<u8>>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = input.by_ref().take(max as u64 + 1).read_to_end(&mut bytes);
        if bytes.len() > max {
            overflow.store(true, Ordering::Release);
        }
        let _ = tx.send(result.map(|_| bytes));
    });
    rx
}
fn run(program: &str, args: &[OsString], max: usize, timeout: Duration) -> Result<Vec<u8>> {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("{program} is not installed or could not start"))?;
    let overflow = Arc::new(AtomicBool::new(false));
    let stdout = pipe_reader(
        child
            .stdout
            .take()
            .context("Converter has no output pipe")?,
        max,
        overflow.clone(),
    );
    let stderr = pipe_reader(
        child.stderr.take().context("Converter has no error pipe")?,
        MAX_PROCESS_STDERR,
        overflow.clone(),
    );
    let deadline = Instant::now() + timeout;
    let status = loop {
        if overflow.load(Ordering::Acquire) || Instant::now() >= deadline {
            #[cfg(unix)]
            {
                let _ = nix::sys::signal::killpg(
                    nix::unistd::Pid::from_raw(child.id() as i32),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
            let _ = child.kill();
            let _ = child.wait();
            if overflow.load(Ordering::Acquire) {
                bail!("{program} exceeded its bounded output limit");
            }
            bail!("{program} timed out");
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(Duration::from_millis(10));
    };
    let output = stdout
        .recv_timeout(Duration::from_secs(1))
        .context("Converter output pipe did not close")??;
    let errors = stderr
        .recv_timeout(Duration::from_secs(1))
        .context("Converter error pipe did not close")??;
    if output.len() > max || errors.len() > MAX_PROCESS_STDERR {
        bail!("{program} exceeded its bounded output limit");
    }
    if !status.success() {
        let detail = String::from_utf8_lossy(&errors)
            .chars()
            .take(600)
            .collect::<String>();
        bail!(
            "{program} failed{}",
            if detail.trim().is_empty() {
                format!(" ({status})")
            } else {
                format!(": {}", detail.trim())
            }
        );
    }
    Ok(output)
}

pub fn sniff_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if bytes.starts_with(b"BM") {
        Some("image/bmp")
    } else if bytes.starts_with(&[0, 0, 1, 0]) {
        Some("image/x-icon")
    } else {
        None
    }
}
fn load_image(bytes: &[u8]) -> Result<DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .context("Image format could not be detected")?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(MAX_IMAGE_PIXELS * 4);
    reader.limits(limits);
    let image = reader
        .decode()
        .context("Image cannot be decoded; this format may need conversion")?;
    if u64::from(image.width()) * u64::from(image.height()) > MAX_IMAGE_PIXELS {
        bail!("Image dimensions exceed the decoder pixel limit");
    }
    Ok(image)
}
fn encode_webp(image: &DynamicImage) -> Result<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    image.write_to(&mut bytes, ImageFormat::WebP)?;
    Ok(bytes.into_inner())
}
fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", STANDARD.encode(bytes))
}
fn image_payload(bytes: &[u8], mime: &str) -> Result<Payload> {
    ensure_size(bytes.len() as u64, MAX_INPUT_BYTES, "Image")?;
    let image = load_image(bytes)?;
    let (width, height) = image.dimensions();
    let url = if matches!(
        mime,
        "image/jpeg" | "image/png" | "image/gif" | "image/webp"
    ) && width.max(height) <= MAX_IMAGE_SIDE
        && bytes.len() <= MAX_IMAGE_URL_BYTES
    {
        data_url(mime, bytes)
    } else {
        let mut image = image.thumbnail(MAX_IMAGE_SIDE, MAX_IMAGE_SIDE);
        let mut encoded = encode_webp(&image)?;
        while encoded.len() > MAX_IMAGE_URL_BYTES && image.width().max(image.height()) > 256 {
            image = image.thumbnail(
                (image.width() * 3 / 4).max(1),
                (image.height() * 3 / 4).max(1),
            );
            encoded = encode_webp(&image)?;
        }
        if encoded.len() > MAX_IMAGE_URL_BYTES {
            bail!("Image cannot be reduced below the payload size limit");
        }
        data_url("image/webp", &encoded)
    };
    Ok(Payload {
        kind: "image".into(),
        url,
        width,
        height,
        ..Default::default()
    })
}
fn is_image_extension(ext: &str) -> bool {
    matches!(
        ext,
        "png"
            | "jpg"
            | "jpeg"
            | "jfif"
            | "pjpeg"
            | "webp"
            | "gif"
            | "bmp"
            | "ico"
            | "avif"
            | "heic"
            | "heif"
            | "tif"
            | "tiff"
            | "psd"
            | "ai"
            | "sketch"
            | "fig"
            | "xd"
    )
}
fn is_office(ext: &str) -> bool {
    matches!(
        ext,
        "docx" | "docm" | "pptx" | "xlsx" | "xlsm" | "odt" | "ods" | "odp"
    )
}
pub fn describe(name: &str, mime: &str) -> FileInfo {
    let lower = name.to_lowercase();
    let base = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
    let ext = base
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or_else(|| match base {
            "dockerfile" => "dockerfile",
            "makefile" | "gnumakefile" => "makefile",
            "readme" | "license" | "changelog" => "txt",
            _ => "",
        });
    let (glyph, label, tone) = if is_image_extension(ext) || mime.starts_with("image/") {
        ("image", "Image", "92, 212, 184")
    } else if matches!(
        ext,
        "mp4" | "mov" | "m4v" | "avi" | "mkv" | "webm" | "wmv" | "flv"
    ) {
        ("video", "Video", "196, 138, 250")
    } else if matches!(
        ext,
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "opus" | "aiff" | "wma"
    ) {
        ("audio", "Audio", "255, 132, 184")
    } else if ext == "pdf" || mime == "application/pdf" {
        ("pdf", "PDF", "255, 112, 104")
    } else if matches!(
        ext,
        "csv" | "tsv" | "xlsx" | "xlsm" | "ods" | "xls" | "numbers"
    ) {
        ("sheet", "Spreadsheet", "112, 204, 132")
    } else if matches!(ext, "pptx" | "ppt" | "odp" | "key") {
        ("slides", "Presentation", "255, 158, 92")
    } else if matches!(
        ext,
        "json"
            | "jsonl"
            | "json5"
            | "jsonc"
            | "ndjson"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "ini"
            | "cfg"
            | "env"
    ) {
        ("braces", "Data", "255, 196, 92")
    } else if matches!(
        ext,
        "rs" | "py"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "java"
            | "kt"
            | "c"
            | "cpp"
            | "h"
            | "go"
            | "rb"
            | "php"
            | "swift"
            | "html"
            | "css"
            | "svg"
            | "sql"
    ) {
        ("code", "Code", "138, 170, 222")
    } else if matches!(ext, "sh" | "bash" | "ps1" | "cmd" | "bat") {
        ("terminal", "Script", "112, 204, 132")
    } else if matches!(ext, "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz") {
        ("archive", "Archive", "204, 162, 122")
    } else {
        ("text", "Text", "168, 170, 180")
    };
    FileInfo {
        ext: ext.into(),
        label: if ext.is_empty() {
            "FILE".into()
        } else {
            ext.to_uppercase().chars().take(5).collect()
        },
        glyph: glyph.into(),
        tone: tone.into(),
        name: label.into(),
    }
}
fn decode_text(bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        let units = bytes[2..].chunks(2).map(|p| {
            if p.len() == 2 {
                if little {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            } else {
                0xfffd
            }
        });
        return Some(
            char::decode_utf16(units)
                .map(|c| c.unwrap_or('\u{fffd}'))
                .collect(),
        );
    }
    let head = &bytes[..bytes.len().min(8192)];
    let controls = head
        .iter()
        .filter(|b| **b < 9 || (**b > 13 && **b < 32 && **b != 27))
        .count();
    if head.contains(&0) || controls as f64 > head.len() as f64 * 0.01 {
        return None;
    }
    let text = match String::from_utf8(bytes.to_vec()) {
        Ok(text) => text,
        Err(_) => bytes.iter().map(|b| cp1251(*b)).collect(),
    };
    Some(text.trim_start_matches('\u{feff}').to_owned())
}
fn cp1251(byte: u8) -> char {
    const HIGH: &str =
        "ЂЃ‚ѓ„…†‡€‰Љ‹ЊЌЋЏђ‘’“”•–—\u{fffd}™љ›њќћџ\u{a0}ЎўЈ¤Ґ¦§Ё©Є«¬\u{ad}®Ї°±Ііґµ¶·ё№є»јЅѕї";
    if byte < 128 {
        char::from(byte)
    } else if byte < 192 {
        HIGH.chars()
            .nth((byte - 128) as usize)
            .unwrap_or('\u{fffd}')
    } else {
        char::from_u32(0x410 + u32::from(byte - 192)).unwrap_or('\u{fffd}')
    }
}
fn text_payload(text: String, path: &str) -> Payload {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut units = 0;
    let mut end = text.len();
    for (at, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > MAX_TEXT_UNITS {
            end = at;
            break;
        }
    }
    let truncated = end < text.len();
    Payload {
        kind: "text".into(),
        text: text[..end].to_owned(),
        path: path.into(),
        truncated,
        ..Default::default()
    }
}
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut empty = 0;
    for line in text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\0', "")
        .lines()
    {
        let line = line.trim_end_matches([' ', '\t']);
        if line.is_empty() {
            empty += 1;
            if empty > 1 {
                continue;
            }
        } else {
            empty = 0;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out.trim().to_owned()
}
fn mathy(text: &str) -> bool {
    let (mut signs, mut greek, mut letters) = (0usize, 0usize, 0usize);
    for ch in text.chars().filter(|c| *c > ' ') {
        letters += 1;
        let code = u32::from(ch);
        if (0x370..=0x3ff).contains(&code) {
            greek += 1;
        } else if (0x2200..=0x22ff).contains(&code)
            || (0x2a00..=0x2aff).contains(&code)
            || (0x27c0..=0x27ef).contains(&code)
            || (0x2070..=0x209f).contains(&code)
            || (0x1d400..=0x1d7ff).contains(&code)
            || (0xe000..=0xf8ff).contains(&code)
            || ch == '\u{fffd}'
        {
            signs += 1;
        }
    }
    if letters > 0 && greek as f64 / (letters as f64) < 0.3 {
        signs += greek;
    }
    signs >= 40 && signs as f64 / (letters.max(1) as f64) >= 0.012
}

struct PageLook {
    ink: f64,
    tints: Vec<f64>,
    darks: Vec<f64>,
}
impl PageLook {
    fn new(image: &DynamicImage) -> Self {
        let image = image.to_rgb8();
        let (w, h) = image.dimensions();
        let mut counts = vec![0.0_f64; 108];
        let mut tints = vec![0.; 108];
        let mut darks = vec![0.; 108];
        let mut ink = 0.;
        for (x, y, p) in image.enumerate_pixels() {
            let cell = ((y * 12 / h).min(11) * 9 + (x * 9 / w).min(8)) as usize;
            counts[cell] += 1.;
            let [r, g, b] = p.0;
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            if max.saturating_sub(min) >= 48 {
                tints[cell] += 1.;
            }
            if f64::from(r) * 0.299 + f64::from(g) * 0.587 + f64::from(b) * 0.114 < 128. {
                darks[cell] += 1.;
            }
            if min < 245 {
                ink += 1.;
            }
        }
        for k in 0..108 {
            tints[k] /= counts[k].max(1.);
            darks[k] /= counts[k].max(1.);
        }
        Self {
            ink: ink / f64::from(w * h),
            tints,
            darks,
        }
    }
}
fn pictured(looks: &[(u32, PageLook)]) -> (Vec<u32>, Vec<u32>) {
    let mut same = [false; 108];
    if looks.len() >= 4 {
        for (k, same) in same.iter_mut().enumerate() {
            *same = looks
                .iter()
                .filter(|(_, l)| l.tints[k] >= 0.12 || l.darks[k] >= 0.3)
                .count() as f64
                / looks.len() as f64
                >= 0.6;
        }
        if same.iter().filter(|v| **v).count() as f64 / 108. > 0.3 {
            same.fill(false);
        }
    }
    let (mut filled, mut visual) = (Vec::new(), Vec::new());
    for (page, look) in looks {
        if look.ink < 0.0008 {
            continue;
        }
        filled.push(*page);
        let mut colour = 0.;
        let mut dense = 0;
        for (k, skip) in same.iter().enumerate() {
            if *skip {
                continue;
            }
            colour += look.tints[k];
            if look.darks[k] >= 0.3 {
                dense += 1;
            }
        }
        if colour / 108. >= 0.02 || dense as f64 / 108. >= 0.03 {
            visual.push(*page);
        }
    }
    (filled, visual)
}

#[derive(Default)]
struct MediaMetadata {
    duration: f64,
    width: u32,
    height: u32,
    audio: bool,
    channels: Option<u32>,
    sample_rate: Option<u32>,
    codec: String,
}
const FORMATS: &str = "mov,matroska,webm,avi,ogg,mp3,wav,flac,aac,asf,flv,mpegts,mpeg,aiff";
fn media_metadata(path: &Path, timeout: Duration) -> Result<MediaMetadata> {
    let bytes = run(
        "ffprobe",
        &[
            "-v".into(),
            "error".into(),
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-format_whitelist".into(),
            FORMATS.into(),
            "-show_format".into(),
            "-show_streams".into(),
            "-of".into(),
            "json".into(),
            path.as_os_str().to_owned(),
        ],
        2_000_000,
        timeout,
    )?;
    let json: Value =
        serde_json::from_slice(&bytes).context("ffprobe returned invalid metadata")?;
    let streams = json["streams"]
        .as_array()
        .context("Media has no readable streams")?;
    let video = streams.iter().find(|s| {
        s["codec_type"] == "video"
            && s.pointer("/disposition/attached_pic")
                .and_then(Value::as_u64)
                != Some(1)
    });
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    let duration = json
        .pointer("/format/duration")
        .and_then(Value::as_str)
        .and_then(|n| n.parse::<f64>().ok())
        .or_else(|| {
            streams
                .iter()
                .filter_map(|s| s["duration"].as_str().and_then(|s| s.parse::<f64>().ok()))
                .filter(|n| n.is_finite())
                .max_by(f64::total_cmp)
        })
        .unwrap_or(0.);
    if video.is_none() && audio.is_none() {
        bail!("Media contains no supported video or audio track");
    }
    Ok(MediaMetadata {
        duration: if duration.is_finite() {
            duration.max(0.)
        } else {
            0.
        },
        width: video
            .and_then(|s| s["width"].as_u64())
            .unwrap_or(0)
            .min(u64::from(u32::MAX)) as u32,
        height: video
            .and_then(|s| s["height"].as_u64())
            .unwrap_or(0)
            .min(u64::from(u32::MAX)) as u32,
        audio: audio.is_some(),
        channels: audio.and_then(|s| s["channels"].as_u64()).map(|n| n as u32),
        sample_rate: audio
            .and_then(|s| s["sample_rate"].as_str())
            .and_then(|n| n.parse().ok()),
        codec: video
            .or(audio)
            .and_then(|s| s["codec_name"].as_str())
            .unwrap_or("")
            .into(),
    })
}
fn frame_at(path: &Path, time: f64, side: u32, timeout: Duration) -> Result<DynamicImage> {
    let bytes = run(
        "ffmpeg",
        &[
            "-v".into(),
            "error".into(),
            "-nostdin".into(),
            "-protocol_whitelist".into(),
            "file,pipe".into(),
            "-format_whitelist".into(),
            FORMATS.into(),
            "-ss".into(),
            format!("{time:.3}").into(),
            "-i".into(),
            path.as_os_str().to_owned(),
            "-map".into(),
            "0:v:0".into(),
            "-frames:v".into(),
            "1".into(),
            "-vf".into(),
            format!("scale={side}:{side}:force_original_aspect_ratio=decrease").into(),
            "-f".into(),
            "image2pipe".into(),
            "-vcodec".into(),
            "png".into(),
            "pipe:1".into(),
        ],
        12_000_000,
        timeout,
    )?;
    load_image(&bytes)
}
fn flat_image(image: &DynamicImage) -> bool {
    let probe = image.thumbnail_exact(24, 24).to_rgb8();
    let (mut sum, mut square) = (0., 0.);
    for p in probe.pixels() {
        let y = 0.299 * f64::from(p[0]) + 0.587 * f64::from(p[1]) + 0.114 * f64::from(p[2]);
        sum += y;
        square += y * y;
    }
    let n = f64::from(probe.width() * probe.height());
    (square / n - (sum / n).powi(2)).max(0.).sqrt() < 6.
}

fn office_text(path: &Path, ext: &str, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    let names = run(
        "unzip",
        &["-Z1".into(), path.as_os_str().to_owned()],
        512_000,
        remaining(deadline)?,
    )?;
    let names = String::from_utf8_lossy(&names);
    let mut wanted: Vec<_> = names
        .lines()
        .filter(|name| {
            if ext.starts_with("od") {
                *name == "content.xml"
            } else if ext.starts_with("doc") {
                *name == "word/document.xml"
            } else if ext == "pptx" {
                numbered_xml(name, "ppt/slides/slide").is_some()
            } else {
                matches!(*name, "xl/sharedStrings.xml" | "xl/workbook.xml")
                    || numbered_xml(name, "xl/worksheets/sheet").is_some()
            }
        })
        .map(str::to_owned)
        .collect();
    if wanted.is_empty() {
        bail!("Office archive contains no supported document XML");
    }
    if wanted.len() > 512 {
        bail!("Office archive has too many document parts");
    }
    wanted.sort_by_key(|name| {
        numbered_xml(
            name,
            if ext == "pptx" {
                "ppt/slides/slide"
            } else {
                "xl/worksheets/sheet"
            },
        )
        .unwrap_or(0)
    });
    let mut files = BTreeMap::new();
    let mut total = 0;
    for name in wanted {
        let bytes = run(
            "unzip",
            &[
                "-p".into(),
                "-qq".into(),
                path.as_os_str().to_owned(),
                name.clone().into(),
            ],
            MAX_XML_BYTES.saturating_sub(total),
            remaining(deadline)?,
        )?;
        total += bytes.len();
        if total > MAX_XML_BYTES {
            bail!("Office document expands beyond its text limit");
        }
        files.insert(
            name,
            String::from_utf8(bytes).context("Office XML is not UTF-8")?,
        );
    }
    if ext.starts_with("od") {
        return xml_text(
            files
                .get("content.xml")
                .context("Document has no content.xml")?,
            XmlMode::Odf,
        )
        .map(|s| tidy(&s));
    }
    if ext.starts_with("doc") {
        return xml_text(
            files
                .get("word/document.xml")
                .context("Document has no document.xml")?,
            XmlMode::Word,
        )
        .map(|s| tidy(&s));
    }
    if ext == "pptx" {
        let mut slides: Vec<_> = files.iter().collect();
        slides.sort_by_key(|(name, _)| numbered_xml(name, "ppt/slides/slide").unwrap_or(0));
        return slides
            .iter()
            .enumerate()
            .map(|(n, (_, xml))| {
                Ok(format!(
                    "Slide {}\n{}",
                    n + 1,
                    tidy(&xml_text(xml, XmlMode::Slides)?)
                ))
            })
            .collect::<Result<Vec<_>>>()
            .map(|s| s.join("\n\n"));
    }
    let shared = files
        .get("xl/sharedStrings.xml")
        .map(|s| shared_strings(s))
        .transpose()?
        .unwrap_or_default();
    let titles = files
        .get("xl/workbook.xml")
        .map(|s| sheet_titles(s))
        .transpose()?
        .unwrap_or_default();
    let mut sheets: Vec<_> = files
        .iter()
        .filter(|(name, _)| name.starts_with("xl/worksheets/"))
        .collect();
    sheets.sort_by_key(|(name, _)| numbered_xml(name, "xl/worksheets/sheet").unwrap_or(0));
    if sheets.is_empty() {
        bail!("Spreadsheet archive has no worksheets");
    }
    sheets
        .iter()
        .enumerate()
        .map(|(n, (_, xml))| {
            Ok(format!(
                "Sheet {}\n{}",
                titles
                    .get(n)
                    .cloned()
                    .unwrap_or_else(|| (n + 1).to_string()),
                sheet_text(xml, &shared)?
            ))
        })
        .collect::<Result<Vec<_>>>()
        .map(|s| s.join("\n\n"))
}
fn numbered_xml(name: &str, prefix: &str) -> Option<u32> {
    let n = name.strip_prefix(prefix)?.strip_suffix(".xml")?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}
#[derive(Clone, Copy)]
enum XmlMode {
    Word,
    Slides,
    Odf,
}
fn xml_string(event: quick_xml::events::BytesText<'_>) -> Result<String> {
    let text = event.decode()?;
    Ok(quick_xml::escape::unescape(&text)?.into_owned())
}
fn xml_text(xml: &str, mode: XmlMode) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    let mut out = String::new();
    let mut depth = 0;
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                depth += 1;
                if depth > 256 {
                    bail!("Office XML nesting is too deep");
                }
                let name = e.name();
                if matches!(name.as_ref(), b"w:tab" | b"text:tab") {
                    out.push('\t');
                }
                if matches!(name.as_ref(), b"w:br" | b"text:line-break") {
                    out.push('\n');
                }
            }
            Event::Empty(e) => {
                let name = e.name();
                if matches!(name.as_ref(), b"w:tab" | b"text:tab") {
                    out.push('\t');
                }
                if matches!(name.as_ref(), b"w:br" | b"text:line-break") {
                    out.push('\n');
                }
            }
            Event::End(e) => {
                depth -= 1;
                let name = e.name();
                if match mode {
                    XmlMode::Word => name.as_ref() == b"w:p",
                    XmlMode::Slides => name.as_ref() == b"a:p",
                    XmlMode::Odf => {
                        matches!(name.as_ref(), b"text:p" | b"text:h" | b"table:table-row")
                    }
                } {
                    out.push('\n');
                }
                if matches!(mode, XmlMode::Odf) && name.as_ref() == b"table:table-cell" {
                    out.push('\t');
                }
            }
            Event::Text(e) => out.push_str(&xml_string(e)?),
            Event::CData(e) => out.push_str(&e.decode()?),
            Event::GeneralRef(e) => out.push_str(&decode_reference(&e.decode()?)?),
            Event::DocType(_) => bail!("Office XML document types are not allowed"),
            Event::Eof => break,
            _ => {}
        }
        if out.len() > MAX_XML_BYTES {
            bail!("Office text exceeds its expansion limit");
        }
    }
    Ok(out)
}
fn decode_reference(name: &str) -> Result<String> {
    quick_xml::escape::unescape(&format!("&{name};"))
        .map(|s| s.into_owned())
        .map_err(Into::into)
}
fn shared_strings(xml: &str) -> Result<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    let (mut out, mut text, mut inside, mut phonetic) = (Vec::new(), String::new(), false, 0usize);
    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                if e.name().as_ref() == b"si" {
                    text.clear();
                    inside = true;
                }
                if e.name().as_ref() == b"rPh" {
                    phonetic += 1;
                }
            }
            Event::End(e) => {
                if e.name().as_ref() == b"rPh" {
                    phonetic = phonetic.saturating_sub(1);
                }
                if e.name().as_ref() == b"si" {
                    out.push(text.clone());
                    inside = false;
                }
            }
            Event::Text(e) if inside && phonetic == 0 => text.push_str(&xml_string(e)?),
            Event::GeneralRef(e) if inside && phonetic == 0 => {
                text.push_str(&decode_reference(&e.decode()?)?)
            }
            Event::DocType(_) => bail!("Office XML document types are not allowed"),
            Event::Eof => break,
            _ => {}
        }
        if out.len() > 100_000 {
            bail!("Spreadsheet has too many shared strings");
        }
    }
    Ok(out)
}
fn sheet_titles(xml: &str) -> Result<Vec<String>> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == b"sheet" => {
                for attr in e.attributes() {
                    let attr = attr?;
                    if attr.key.as_ref() == b"name" {
                        out.push(
                            attr.decode_and_unescape_value(reader.decoder())?
                                .into_owned(),
                        );
                    }
                }
            }
            Event::DocType(_) => bail!("Office XML document types are not allowed"),
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}
fn sheet_text(xml: &str, shared: &[String]) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    let (mut rows, mut cells, mut kind, mut text, mut in_cell, mut column, mut in_value) = (
        Vec::new(),
        Vec::<String>::new(),
        String::new(),
        String::new(),
        false,
        0usize,
        false,
    );
    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) if e.name().as_ref() == b"c" => {
                in_cell = true;
                text.clear();
                kind.clear();
                column = cells.len();
                for attr in e.attributes() {
                    let attr = attr?;
                    let value = attr.decode_and_unescape_value(reader.decoder())?;
                    match attr.key.as_ref() {
                        b"r" => {
                            column = column_index(&value)?;
                        }
                        b"t" => kind = value.into_owned(),
                        _ => {}
                    }
                }
                if column >= 16384 {
                    bail!("Spreadsheet cell exceeds the maximum column");
                }
            }
            Event::Start(e) if in_cell && matches!(e.name().as_ref(), b"v" | b"t") => {
                in_value = true
            }
            Event::End(e) if matches!(e.name().as_ref(), b"v" | b"t") => in_value = false,
            Event::Text(e) if in_cell && in_value => text.push_str(&xml_string(e)?),
            Event::GeneralRef(e) if in_cell && in_value => {
                text.push_str(&decode_reference(&e.decode()?)?)
            }
            Event::End(e) if e.name().as_ref() == b"c" => {
                in_cell = false;
                let value = match kind.as_str() {
                    "s" => text
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| shared.get(n))
                        .cloned()
                        .unwrap_or_default(),
                    "b" => if text == "1" { "TRUE" } else { "FALSE" }.into(),
                    _ => text.clone(),
                };
                cells.resize(cells.len().max(column + 1), String::new());
                cells[column] = value.replace(['\t', '\n'], " ");
            }
            Event::End(e) if e.name().as_ref() == b"row" => {
                if !cells.is_empty() {
                    rows.push(cells.join("\t"));
                    cells.clear();
                }
                if rows.len() >= 5000 {
                    break;
                }
            }
            Event::DocType(_) => bail!("Office XML document types are not allowed"),
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(rows.join("\n"))
}
fn column_index(reference: &str) -> Result<usize> {
    let mut n = 0usize;
    for ch in reference.chars().take_while(|ch| ch.is_ascii_uppercase()) {
        n = n
            .checked_mul(26)
            .and_then(|n| n.checked_add((ch as u8 - b'A' + 1) as usize))
            .context("Spreadsheet column index overflow")?;
    }
    if n == 0 {
        bail!("Spreadsheet cell has no valid column reference");
    }
    Ok(n - 1)
}

fn attribute(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '&' => "&amp;".into(),
            '"' => "&quot;".into(),
            '<' => "&lt;".into(),
            '\n' | '\r' => " ".into(),
            c => c.to_string(),
        })
        .collect()
}
fn file_block(item: &Attachment, agent: bool) -> String {
    let payload = &item.payload;
    let path = if agent && !payload.path.is_empty() {
        format!(" path=\"{}\"", attribute(&payload.path))
    } else {
        String::new()
    };
    let note = if item.note.is_empty() {
        String::new()
    } else {
        format!(" note=\"{}\"", attribute(&item.note))
    };
    let pages = if payload.pdf {
        format!(" pages=\"{}\"", payload.pages)
    } else {
        String::new()
    };
    let head = format!(
        "<file name=\"{}\"{note}{path}{pages}",
        attribute(&item.name)
    );
    if payload.kind == "text" {
        return format!(
            "{head}{}>\n{}\n</file>",
            if payload.truncated {
                " truncated=\"true\""
            } else {
                ""
            },
            payload.text
        );
    }
    if matches!(payload.kind.as_str(), "video" | "audio") {
        return format!(
            "{head} size=\"{}\" duration=\"{:.1} s\" resolution=\"{}×{}\">{}</file>",
            item.size,
            payload.duration,
            payload.width,
            payload.height,
            if payload.kind == "audio" {
                "Audio metadata only; no speech transcript was generated."
            } else if agent && !payload.path.is_empty() {
                "A video. Watch it with video_frames at this path."
            } else {
                "Video metadata only; its frames have not been sent."
            }
        );
    }
    let explanation = if let Some(error) = &item.error {
        error.clone()
    } else if payload.pdf && !payload.pictures.is_empty() {
        "This PDF has no text; the selected pages follow as pictures.".into()
    } else {
        "The app could not extract this file's contents.".into()
    };
    format!("{head} size=\"{}\">{}</file>", item.size, explanation)
}
/// The same image-first/text-file-last ordering used by chat-helpers.js userContent.
pub fn openai_content(text: &str, attachments: &[Attachment], agent: bool) -> Value {
    if attachments.is_empty() {
        return json!(text);
    }
    let (mut parts, mut files, mut pages) = (Vec::new(), Vec::new(), Vec::new());
    let mut room = 16usize;
    for item in attachments {
        if item.payload.kind == "image" && item.status != AttachmentStatus::Error {
            parts.push(json!({"type":"text","text":format!("Image {}{}",item.name,if item.note.is_empty(){String::new()}else{format!(". The user's note: {}",item.note)})}));
            parts.push(json!({"type":"image_url","image_url":{"url":item.payload.url}}));
        } else {
            files.push(file_block(item, agent));
            for picture in item.payload.pictures.iter().take(room) {
                pages.push(
                    json!({"type":"text","text":format!("Page {} of {}",picture.page,item.name)}),
                );
                pages.push(json!({"type":"image_url","image_url":{"url":picture.url}}));
            }
            room = room.saturating_sub(item.payload.pictures.len());
        }
    }
    parts.extend(pages);
    if !text.is_empty() {
        files.push(text.to_owned());
    }
    let body = files.join("\n\n");
    if parts.is_empty() {
        json!(body)
    } else {
        if !body.is_empty() {
            parts.push(json!({"type":"text","text":body}));
        }
        json!(parts)
    }
}
pub fn anthropic_content(text: &str, attachments: &[Attachment], agent: bool) -> Value {
    anthropic_wire_content(openai_content(text, attachments, agent))
}
pub(crate) fn anthropic_wire_content(openai: Value) -> Value {
    let Some(parts) = openai.as_array() else {
        return openai;
    };
    json!(parts.iter().map(|part|{if part["type"]=="image_url"{let url=part.pointer("/image_url/url").and_then(Value::as_str).unwrap_or("");if let Some((metadata,data))=url.strip_prefix("data:").and_then(|s|s.split_once(";base64,")){json!({"type":"image","source":{"type":"base64","media_type":metadata,"data":data}})}else{json!({"type":"text","text":"An attachment image could not be encoded."})}}else{part.clone()}}).collect::<Vec<_>>())
}

#[cfg(test)]
mod process_tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn converter_output_and_time_are_bounded() {
        assert!(
            run(
                "sh",
                &["-c".into(), "printf '01234567890123456789'".into()],
                8,
                Duration::from_secs(1)
            )
            .is_err()
        );
        let at = Instant::now();
        assert!(
            run(
                "sh",
                &["-c".into(), "sleep 10".into()],
                100,
                Duration::from_millis(40)
            )
            .is_err()
        );
        assert!(at.elapsed() < Duration::from_secs(2));
    }
}
