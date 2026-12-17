//! Poppler reads through the existing contained command lifecycle; user files are never written.
use super::*;
use crate::commands::{Commands, RawProcess};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{collections::BTreeMap, ffi::OsString, fs, io::Read, time::Duration};
pub(super) struct Programs {
    pub info: PathBuf,
    pub text: PathBuf,
    pub picture: PathBuf,
}
impl Default for Programs {
    fn default() -> Self {
        Self {
            info: "pdfinfo".into(),
            text: "pdftotext".into(),
            picture: "pdftoppm".into(),
        }
    }
}
struct Temporary(PathBuf);
impl Temporary {
    fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("scoria-proof-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self(path))
    }
}
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
pub(super) async fn run(
    host: &Host<'_>,
    program: &Path,
    args: Vec<OsString>,
    output: Option<&Path>,
    limit: u64,
) -> Result<String> {
    host.check()?;
    let seconds = host
        .control
        .deadline
        .saturating_duration_since(Instant::now())
        .as_secs_f64();
    ensure!(seconds >= 1., "Plan proof timed out");
    let commands = Commands::default();
    let request = RawProcess {
        executable: program.as_os_str().into(),
        args,
        cwd: host.workspace.clone(),
        environment: std::env::vars_os().collect::<BTreeMap<_, _>>(),
        input: vec![],
        seconds: seconds.min(45.),
    };
    let result = commands.capture(request, true, &host.control.cancel);
    tokio::pin!(result);
    let mut tick = tokio::time::interval(Duration::from_millis(10));
    let result = loop {
        tokio::select! {
            result=&mut result=>break result?,
            _=tick.tick()=>{
                host.check()?;
                if let Some(output)=output && let Ok(stat)=fs::metadata(output) && stat.len()>limit {
                    return Err(ReadLimit("PDF converter exceeded its bounded output limit").into());
                }
            }
        }
    };
    host.check()?;
    ensure!(
        result["code"] == 0 && result["cancelled"] != true && result["timedOut"] != true,
        "PDF converter failed: {}",
        result["stderr"]
            .as_str()
            .or(result["error"].as_str())
            .unwrap_or("no successful result")
    );
    Ok(result["stdout"].as_str().unwrap_or("").into())
}
fn read_output(host: &Host<'_>, path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    let mut file = fs::File::open(path)?;
    let mut chunk = [0; 16384];
    loop {
        host.check()?;
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        if bytes.len() as u64 + n as u64 > limit {
            return Err(ReadLimit("PDF converter exceeded its bounded output limit").into());
        }
        host.budget(n)?;
        bytes.extend_from_slice(&chunk[..n]);
    }
    Ok(bytes)
}
pub(super) async fn study(host: &Host<'_>, path: &Path) -> Result<Value> {
    let temp = Temporary::new()?;
    let info = run(
        host,
        &host.pdf_tools.info,
        vec![path.as_os_str().into()],
        None,
        65536,
    )
    .await?;
    let pages = info
        .lines()
        .find_map(|s| {
            s.strip_prefix("Pages:")
                .and_then(|s| s.trim().parse::<u64>().ok())
        })
        .context("PDF converter did not report page count")?;
    let output = temp.0.join("text.txt");
    run(
        host,
        &host.pdf_tools.text,
        vec![
            "-enc".into(),
            "UTF-8".into(),
            path.as_os_str().into(),
            output.as_os_str().into(),
        ],
        Some(&output),
        20 * 1024 * 1024,
    )
    .await?;
    let text = String::from_utf8_lossy(&read_output(host, &output, 20 * 1024 * 1024)?)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\0', "");
    // Chrome's selection joins nonempty pages with one newline. Keep Poppler's
    // delimiter until this boundary is normalized, preserving in-page paragraphs.
    let text = text
        .split('\u{c}')
        .map(str::trim)
        .filter(|page| !page.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let text = documents::re("[ \\t]+\\n").replace_all(&text, "\n");
    let text = documents::re("\\n{3,}")
        .replace_all(&text, "\n\n")
        .trim()
        .to_owned();
    Ok(json!({"kind":"PDF","text":text,"pages":pages,"headings":[]}))
}
pub(super) async fn pictures(host: &Host<'_>, given: &Value) -> Result<Value> {
    let path = host.checked(Path::new(
        given.as_str().context("PDF path must be a string")?,
    ))?;
    let result = page_pictures(host, &path).await;
    host.check()?;
    // Source PlanProof's optional PDF reader catches viewer/converter failures.
    // Admission, cancellation and explicit resource limits remain real errors.
    match result {
        Err(error) if !error.is::<ReadLimit>() => Ok(Value::Null),
        other => other,
    }
}
async fn page_pictures(host: &Host<'_>, path: &Path) -> Result<Value> {
    let stat = fs::metadata(path)?;
    ensure!(stat.is_file(), "Proof PDF is not a regular file");
    ensure!(stat.len() <= 256 * 1024 * 1024, "PDF is too large to read");
    let mut header = Vec::new();
    fs::File::open(path)?.take(1024).read_to_end(&mut header)?;
    host.budget(header.len())?;
    ensure!(
        header
            .iter()
            .take(1024)
            .copied()
            .collect::<Vec<_>>()
            .windows(5)
            .any(|w| w == b"%PDF-"),
        "This file is not a PDF"
    );
    drop(header);
    let info = run(
        host,
        &host.pdf_tools.info,
        vec![path.as_os_str().into()],
        None,
        65536,
    )
    .await?;
    let pages = info
        .lines()
        .find_map(|s| {
            s.strip_prefix("Pages:")
                .and_then(|s| s.trim().parse::<u64>().ok())
        })
        .context("PDF converter did not report page count")?;
    let temp = Temporary::new()?;
    let mut images = vec![];
    for page in 1..=pages.min(2) {
        let prefix = temp.0.join(format!("page{page}"));
        let file = prefix.with_extension("jpg");
        run(
            host,
            &host.pdf_tools.picture,
            vec![
                "-f".into(),
                page.to_string().into(),
                "-l".into(),
                page.to_string().into(),
                "-singlefile".into(),
                "-scale-to".into(),
                "1400".into(),
                "-jpeg".into(),
                "-jpegopt".into(),
                "quality=85".into(),
                path.as_os_str().into(),
                prefix.as_os_str().into(),
            ],
            Some(&file),
            12_000_000,
        )
        .await?;
        let bytes = read_output(host, &file, 12_000_000)?;
        ensure!(
            crate::attachments::sniff_image(&bytes) == Some("image/jpeg"),
            "PDF converter returned no valid page picture"
        );
        let (width, height) = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()?
            .into_dimensions()?;
        ensure!(
            width > 0 && height > 0 && width.max(height) <= 1400,
            "PDF converter returned an invalid page size"
        );
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        images.push(json!({"label":format!("Page {page} of {name}"),"url":format!("data:image/jpeg;base64,{}",STANDARD.encode(bytes))}));
    }
    Ok(json!({"images":images}))
}
