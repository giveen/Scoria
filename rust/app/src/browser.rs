//! An owned, isolated Chrome process controlled through the DevTools Protocol.
//! UI callers run these blocking operations off the GPUI rendering thread.
use anyhow::{Context, Result, bail};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{BufRead, BufReader, Read},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use tungstenite::{Message, WebSocket};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const PROFILE_MARKER: &str = ".scoria-managed-browser";
mod process;
pub mod proof;
use process::OwnedProcess;
pub use process::{BrowserShutdown, prepare_shutdown};

#[derive(Clone, Debug)]
pub struct BrowserOptions {
    pub profile_dir: PathBuf,
    pub executable: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    /// Explicit test-environment override; production callers keep this false.
    pub test_no_sandbox: bool,
    pub software_rendering: bool,
}
impl Default for BrowserOptions {
    fn default() -> Self {
        Self {
            profile_dir: dirs::data_local_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("Scoria/native-browser"),
            executable: None,
            width: 1280,
            height: 720,
            test_no_sandbox: false,
            software_rendering: false,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TabInfo {
    pub id: String,
    pub chat: String,
    pub url: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
    pub can_go_back: bool,
    pub can_go_forward: bool,
}
struct Tab {
    info: TabInfo,
    target: String,
    session: String,
    refs: BTreeMap<String, (i64, usize, String)>,
}
struct Inner {
    child: Option<Arc<OwnedProcess>>,
    socket: WebSocket<TcpStream>,
    next_id: u64,
    tabs: BTreeMap<String, Tab>,
    events: VecDeque<Value>,
    width: u32,
    height: u32,
    proof: Option<proof::Policy>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            child.stop();
        }
    }
}
pub struct Browser {
    inner: Mutex<Inner>,
    logs: Arc<Mutex<VecDeque<String>>>,
    profile_dir: PathBuf,
}

struct ChildGuard(Option<Arc<OwnedProcess>>);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(child) = self.0.take() {
            child.stop();
        }
    }
}

pub fn discover_executable() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(paths) = std::env::var_os("PATH") {
        for path in std::env::split_paths(&paths) {
            for binary in [
                "google-chrome",
                "google-chrome-stable",
                "chromium",
                "chromium-browser",
                "chrome.exe",
            ] {
                candidates.push(path.join(binary));
            }
        }
    }
    candidates.extend([
        PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        PathBuf::from("/usr/bin/google-chrome"),
        PathBuf::from("/usr/bin/chromium"),
    ]);
    for variable in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
        if let Some(path) = std::env::var_os(variable) {
            candidates.push(PathBuf::from(path).join("Google/Chrome/Application/chrome.exe"));
        }
    }
    candidates.into_iter().find(|path| path.is_file())
}

fn dimensions(width: u32, height: u32) -> Result<()> {
    if !(64..=4096).contains(&width) || !(64..=4096).contains(&height) {
        bail!("Browser viewport must be between 64 and 4096 pixels per dimension");
    }
    Ok(())
}
fn safe_url(given: &str) -> Result<String> {
    let given = given.trim();
    if given == "about:blank" {
        return Ok(given.into());
    }
    let candidate = if given.contains("://") {
        given.to_owned()
    } else {
        format!("https://{given}")
    };
    let url = reqwest::Url::parse(&candidate).context("Invalid browser URL")?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("Browser navigation requires an HTTP(S) URL without embedded credentials");
    }
    Ok(url.to_string())
}

impl Browser {
    pub fn launch(options: BrowserOptions) -> Result<Self> {
        Self::launch_controlled(options, None)
    }
    fn launch_controlled(
        options: BrowserOptions,
        control: Option<crate::proof_io::Control>,
    ) -> Result<Self> {
        if let Some(control) = &control {
            control.check()?;
        }
        dimensions(options.width, options.height)?;
        let executable = options
            .executable
            .clone()
            .or_else(discover_executable)
            .context("Chrome or Chromium is not installed; select a browser executable")?;
        fs::create_dir_all(&options.profile_dir)?;
        let marker = options.profile_dir.join(PROFILE_MARKER);
        if !marker.exists() {
            if fs::read_dir(&options.profile_dir)?.next().is_some() {
                bail!("Refusing to use an existing browser profile that is not owned by Scoria");
            }
            fs::write(&marker, uuid::Uuid::new_v4().to_string())?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&options.profile_dir, fs::Permissions::from_mode(0o700))?;
        }
        let active_port = options.profile_dir.join("DevToolsActivePort");
        // A live profile must never be attached to accidentally. Chrome's own
        // singleton lock still supplies the final cross-process exclusion.
        if options.profile_dir.join("SingletonLock").exists()
            || fs::symlink_metadata(options.profile_dir.join("SingletonLock")).is_ok()
        {
            bail!("The Scoria browser profile is already in use");
        }
        match fs::remove_file(&active_port) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        let mut command = Command::new(&executable);
        if control.is_some() {
            command.arg("--mute-audio");
        }
        command.env("XDG_CACHE_HOME", options.profile_dir.join("cache"));
        command
            .args([
                "--headless=new",
                "--remote-debugging-address=127.0.0.1",
                "--remote-debugging-port=0",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-sync",
                "--disable-default-apps",
                "--disable-extensions",
                "--disable-dev-shm-usage",
                "--force-device-scale-factor=1",
            ])
            .arg(format!("--user-data-dir={}", options.profile_dir.display()))
            .arg(format!(
                "--window-size={},{}",
                options.width, options.height
            ));
        if options.test_no_sandbox {
            command.arg("--no-sandbox");
        }
        if options.software_rendering {
            command.args(["--disable-gpu", "--disable-gpu-compositing"]);
        }
        command
            .arg("about:blank")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        if let Some(control) = &control {
            control.check()?;
        }
        let child = OwnedProcess::spawn(&mut command)?;
        let logs = Arc::new(Mutex::new(VecDeque::new()));
        if let Some(stderr) = child.stderr() {
            let logs = logs.clone();
            thread::spawn(move || {
                for line in BufReader::new(stderr).lines() {
                    let Ok(line) = line else {
                        break;
                    };
                    if let Ok(mut logs) = logs.lock() {
                        while logs.len() >= 40 {
                            logs.pop_front();
                        }
                        logs.push_back(line.chars().take(4096).collect());
                    }
                }
            });
        }
        let mut guard = ChildGuard(Some(child));
        let started = Instant::now();
        let (port, path) = loop {
            if let Some(control) = &control {
                control.check()?;
            }
            if let Some(status) = guard
                .0
                .as_ref()
                .context("Browser process is missing")?
                .try_wait()?
            {
                let tail = logs
                    .lock()
                    .map(|logs| logs.iter().cloned().collect::<Vec<_>>().join("\n"))
                    .unwrap_or_default();
                bail!(
                    "Isolated Chrome exited ({status}). Standard sandbox is {}. {tail}",
                    if options.test_no_sandbox {
                        "explicitly disabled for this test"
                    } else {
                        "enabled"
                    }
                );
            }
            if let Ok(text) = fs::read_to_string(&active_port) {
                let mut lines = text.lines();
                if let (Some(port), Some(path)) = (lines.next(), lines.next())
                    && let Ok(port) = port.parse::<u16>()
                    && port > 0
                    && path.starts_with("/devtools/browser/")
                {
                    break (port, path.to_owned());
                }
            }
            if started.elapsed() > Duration::from_secs(20) {
                bail!("Isolated Chrome did not expose its DevTools endpoint within 20 seconds");
            }
            thread::sleep(Duration::from_millis(25));
        };
        let address: SocketAddr = format!("127.0.0.1:{port}").parse()?;
        let stream = TcpStream::connect_timeout(&address, Duration::from_secs(5))?;
        let socket = handshake_devtools_controlled(
            stream,
            &format!("ws://127.0.0.1:{port}{path}"),
            Duration::from_secs(5),
            control.as_ref(),
        )?;
        if control.is_some() {
            socket
                .get_ref()
                .set_read_timeout(Some(Duration::from_millis(25)))?;
        }
        let mut inner = Inner {
            child: guard.0.take(),
            socket,
            next_id: 1,
            tabs: BTreeMap::new(),
            events: VecDeque::new(),
            width: options.width,
            height: options.height,
            proof: control.map(proof::Policy::new),
        };
        inner.call(
            None,
            "Browser.setDownloadBehavior",
            json!({"behavior":"deny"}),
        )?;
        Ok(Self {
            inner: Mutex::new(inner),
            logs,
            profile_dir: options.profile_dir,
        })
    }

    pub fn profile_dir(&self) -> &Path {
        &self.profile_dir
    }
    pub fn logs(&self) -> Result<Vec<String>> {
        Ok(self
            .logs
            .lock()
            .map_err(|_| anyhow::anyhow!("Browser log lock poisoned"))?
            .iter()
            .cloned()
            .collect())
    }
    pub fn pid(&self) -> Result<Option<u32>> {
        Ok(self.lock()?.child.as_ref().and_then(|child| child.id()))
    }
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Inner>> {
        self.inner
            .lock()
            .map_err(|_| anyhow::anyhow!("Browser state lock poisoned"))
    }
    pub fn create_tab(&self, chat: &str, url: &str) -> Result<TabInfo> {
        if chat.trim().is_empty() {
            bail!("A browser tab must belong to a chat");
        }
        let url = safe_url(url)?;
        let mut inner = self.lock()?;
        let target =
            inner.call(None, "Target.createTarget", json!({"url":"about:blank"}))?["targetId"]
                .as_str()
                .context("Chrome did not return a target identifier")?
                .to_owned();
        let session = inner.call(
            None,
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
        )?["sessionId"]
            .as_str()
            .context("Chrome did not return a target session")?
            .to_owned();
        for method in ["Page.enable", "Runtime.enable", "DOM.enable"] {
            inner.call(Some(&session), method, json!({}))?;
        }
        inner.call(
            Some(&session),
            "Page.setLifecycleEventsEnabled",
            json!({"enabled":true}),
        )?;
        let width = inner.width;
        let height = inner.height;
        inner.call(
            Some(&session),
            "Emulation.setDeviceMetricsOverride",
            json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false}),
        )?;
        let id = uuid::Uuid::new_v4().to_string();
        let info = TabInfo {
            id: id.clone(),
            chat: chat.into(),
            url: "about:blank".into(),
            title: String::new(),
            width,
            height,
            can_go_back: false,
            can_go_forward: false,
        };
        inner.tabs.insert(
            id.clone(),
            Tab {
                info,
                target,
                session,
                refs: BTreeMap::new(),
            },
        );
        inner.navigate(&id, &url)?;
        inner.info(&id)
    }
    pub fn tabs(&self, chat: &str) -> Result<Vec<TabInfo>> {
        let mut inner = self.lock()?;
        let ids = inner
            .tabs
            .iter()
            .filter(|(_, tab)| tab.info.chat == chat)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        ids.iter().map(|id| inner.info(id)).collect()
    }
    pub fn info(&self, id: &str) -> Result<TabInfo> {
        self.lock()?.info(id)
    }
    pub fn navigate(&self, id: &str, url: &str) -> Result<TabInfo> {
        let url = safe_url(url)?;
        let mut inner = self.lock()?;
        inner.navigate(id, &url)?;
        inner.info(id)
    }
    pub fn back(&self, id: &str) -> Result<TabInfo> {
        self.lock()?.history(id, -1)
    }
    pub fn forward(&self, id: &str) -> Result<TabInfo> {
        self.lock()?.history(id, 1)
    }
    pub fn reload(&self, id: &str) -> Result<TabInfo> {
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        inner.call(Some(&session), "Page.reload", json!({}))?;
        inner.wait_ready(id)?;
        inner.info(id)
    }
    pub fn stop_loading(&self, id: &str) -> Result<()> {
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        inner.call(Some(&session), "Page.stopLoading", json!({}))?;
        Ok(())
    }
    pub fn close_tab(&self, id: &str) -> Result<()> {
        let mut inner = self.lock()?;
        let target = inner
            .tabs
            .get(id)
            .context("Unknown browser tab")?
            .target
            .clone();
        inner.call(None, "Target.closeTarget", json!({"targetId":target}))?;
        inner.tabs.remove(id);
        Ok(())
    }
    pub fn resize(&self, id: &str, width: u32, height: u32) -> Result<()> {
        dimensions(width, height)?;
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        inner.call(
            Some(&session),
            "Emulation.setDeviceMetricsOverride",
            json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":false}),
        )?;
        let tab = inner.tabs.get_mut(id).context("Unknown browser tab")?;
        tab.info.width = width;
        tab.info.height = height;
        Ok(())
    }
    pub fn screenshot(&self, id: &str) -> Result<Vec<u8>> {
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        let result = inner.call(
            Some(&session),
            "Page.captureScreenshot",
            json!({"format":"png","fromSurface":true,"captureBeyondViewport":false}),
        )?;
        let data = result["data"]
            .as_str()
            .context("Chrome did not return a screenshot")?;
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .context("Chrome screenshot is not valid base64")
    }
    pub fn evaluate(&self, id: &str, expression: &str) -> Result<Value> {
        self.lock()?.evaluate(id, expression, None, true)
    }
    /// Render a static export in this owned tab. Block all page resource requests before
    /// inserting the document; neither model HTML nor the user's host browser is involved.
    pub fn print_html_pdf(&self, id: &str, html: &str) -> Result<Vec<u8>> {
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        inner.call(Some(&session), "Network.enable", json!({}))?;
        inner.call(
            Some(&session),
            "Network.setBlockedURLs",
            json!({"urls":["*"]}),
        )?;
        let frame =
            inner.call(Some(&session), "Page.getFrameTree", json!({}))?["frameTree"]["frame"]["id"]
                .as_str()
                .context("PDF page has no root frame")?
                .to_owned();
        inner.call(
            Some(&session),
            "Page.setDocumentContent",
            json!({"frameId":frame,"html":html}),
        )?;
        inner.evaluate(id, "document.fonts.ready.then(()=>true)", None, true)?;
        let result = inner.call(
            Some(&session),
            "Page.printToPDF",
            json!({"printBackground":true}),
        )?;
        let data = result["data"]
            .as_str()
            .context("Chrome did not return a PDF")?;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .context("Chrome PDF is not valid base64")?;
        if !bytes.starts_with(b"%PDF-") {
            bail!("Chrome returned an invalid PDF");
        }
        Ok(bytes)
    }

    pub fn read(&self, id: &str) -> Result<Value> {
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        let frames = inner.call(Some(&session), "Page.getFrameTree", json!({}))?;
        let frame = frames
            .pointer("/frameTree/frame/id")
            .and_then(Value::as_str)
            .context("Browser page has no main frame")?;
        let context = inner.call(
            Some(&session),
            "Page.createIsolatedWorld",
            json!({"frameId":frame,"worldName":"scoria-native-browser"}),
        )?["executionContextId"]
            .as_i64()
            .context("Chrome did not create an isolated page reader")?;
        let token = format!("__scoria_refs_{}", uuid::Uuid::new_v4().simple());
        let script = format!(
            r#"(()=>{{const key={};const refs=new Map();globalThis[key]=refs;let n=0;const elements=[];for(const el of document.querySelectorAll('a,button,input,textarea,select,[role],[contenteditable]')){{const box=el.getBoundingClientRect();const style=getComputedStyle(el);if(!box.width||!box.height||style.visibility==='hidden'||style.display==='none')continue;if(elements.length>=400)break;const index=n++;refs.set(index,el);const type=String(el.type||'');elements.push({{index,role:el.getAttribute('role')||el.tagName.toLowerCase(),label:(el.getAttribute('aria-label')||el.getAttribute('title')||el.getAttribute('placeholder')||el.innerText||el.textContent||'').trim().slice(0,240),value:type==='password'?'':String(el.value||'').slice(0,400),href:el.href||'',type,disabled:!!el.disabled,box:{{x:box.x,y:box.y,width:box.width,height:box.height}}}});}}return{{url:location.href,title:document.title,text:(document.body?.innerText||'').slice(0,40000),elements}};}})()"#,
            serde_json::to_string(&token)?
        );
        let mut result = inner.evaluate(id, &script, Some(context), true)?;
        let mut refs = BTreeMap::new();
        let generation = uuid::Uuid::new_v4().simple().to_string();
        if let Some(elements) = result.get_mut("elements").and_then(Value::as_array_mut) {
            for el in elements {
                let index = el["index"]
                    .as_u64()
                    .context("Browser reader returned an invalid reference")?
                    as usize;
                let reference = format!("r{}-{index}", &generation[..8]);
                el["ref"] = json!(reference);
                refs.insert(reference, (context, index, token.clone()));
                if let Some(object) = el.as_object_mut() {
                    object.remove("index");
                }
            }
        }
        inner.tabs.get_mut(id).context("Unknown browser tab")?.refs = refs;
        result["frames"] = frames["frameTree"].clone();
        Ok(result)
    }
    pub fn click_ref(&self, id: &str, reference: &str) -> Result<()> {
        self.ref_action(
            id,
            reference,
            "el.scrollIntoView({block:'center'});el.click();true",
        )?;
        Ok(())
    }
    pub fn fill_ref(&self, id: &str, reference: &str, text: &str) -> Result<()> {
        let mut inner = self.lock()?;
        let (context, index, token) = inner.reference(id, reference)?;
        let script = format!(
            "(()=>{{const el=globalThis[{}]?.get({index});if(!el||!el.isConnected)throw Error('Stale browser reference');el.focus();if(el.select)el.select();else if(el.isContentEditable){{const r=document.createRange();r.selectNodeContents(el);const s=getSelection();s.removeAllRanges();s.addRange(r);}}else throw Error('Reference is not an editable field');return true;}})()",
            serde_json::to_string(&token)?
        );
        inner.evaluate(id, &script, Some(context), true)?;
        inner.insert_text(id, text)
    }
    pub fn select_ref(&self, id: &str, reference: &str, value: &str) -> Result<()> {
        let action = format!(
            "if(el.tagName!=='SELECT')throw Error('Reference is not a select');el.value={};el.dispatchEvent(new Event('input',{{bubbles:true}}));el.dispatchEvent(new Event('change',{{bubbles:true}}));true",
            serde_json::to_string(value)?
        );
        self.ref_action(id, reference, &action)?;
        Ok(())
    }
    fn ref_action(&self, id: &str, reference: &str, action: &str) -> Result<Value> {
        let mut inner = self.lock()?;
        let (context, index, token) = inner.reference(id, reference)?;
        let script = format!(
            "(()=>{{const el=globalThis[{}]?.get({index});if(!el||!el.isConnected)throw Error('Stale browser reference');{action}}})()",
            serde_json::to_string(&token)?
        );
        inner.evaluate(id, &script, Some(context), true)
    }
    pub fn insert_text(&self, id: &str, text: &str) -> Result<()> {
        self.lock()?.insert_text(id, text)
    }
    pub fn click(&self, id: &str, x: f64, y: f64) -> Result<()> {
        let mut inner = self.lock()?;
        inner.mouse(id, "mouseMoved", x, y, "none", 0)?;
        inner.mouse(id, "mousePressed", x, y, "left", 1)?;
        inner.mouse(id, "mouseReleased", x, y, "left", 1)
    }
    pub fn mouse(
        &self,
        id: &str,
        kind: &str,
        x: f64,
        y: f64,
        button: &str,
        click_count: u32,
    ) -> Result<()> {
        self.lock()?.mouse(id, kind, x, y, button, click_count)
    }
    pub fn scroll(&self, id: &str, x: f64, y: f64, delta_x: f64, delta_y: f64) -> Result<()> {
        if ![x, y, delta_x, delta_y].iter().all(|v| v.is_finite()) {
            bail!("Browser scroll coordinates must be finite");
        }
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        inner.call(
            Some(&session),
            "Input.dispatchMouseEvent",
            json!({"type":"mouseWheel","x":x,"y":y,"deltaX":delta_x,"deltaY":delta_y}),
        )?;
        Ok(())
    }
    pub fn key(&self, id: &str, key: &str, modifiers: u32) -> Result<()> {
        if modifiers > 15 {
            bail!("Invalid browser key modifier mask");
        }
        let code = match key {
            "Enter" => 13,
            "Tab" => 9,
            "Backspace" => 8,
            "Escape" => 27,
            "Delete" => 46,
            "ArrowLeft" => 37,
            "ArrowUp" => 38,
            "ArrowRight" => 39,
            "ArrowDown" => 40,
            "Home" => 36,
            "End" => 35,
            "PageUp" => 33,
            "PageDown" => 34,
            value if value.len() == 1 && value.as_bytes()[0].is_ascii_alphanumeric() => {
                i32::from(value.as_bytes()[0].to_ascii_uppercase())
            }
            _ => 0,
        };
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        for kind in ["keyDown", "keyUp"] {
            let mut params = json!({"type":kind,"key":key,"modifiers":modifiers,"windowsVirtualKeyCode":code,"nativeVirtualKeyCode":code});
            if key == "Enter" && kind == "keyDown" {
                params["text"] = json!("\r");
            }
            inner.call(Some(&session), "Input.dispatchKeyEvent", params)?;
        }
        Ok(())
    }
    pub fn handle_dialog(&self, id: &str, accept: bool, prompt: &str) -> Result<()> {
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        inner.call(
            Some(&session),
            "Page.handleJavaScriptDialog",
            json!({"accept":accept,"promptText":prompt}),
        )?;
        Ok(())
    }

    /// Paths are checked against the chat workspace and the whole private profile.
    pub fn upload_files(
        &self,
        id: &str,
        selector: &str,
        files: &[PathBuf],
        cwd: &Path,
        private_root: &Path,
    ) -> Result<()> {
        if files.is_empty() || files.len() > 50 {
            bail!("Select between 1 and 50 files to upload");
        }
        let files = files
            .iter()
            .map(|file| {
                let full = crate::tools::resolve(cwd, private_root, &file.to_string_lossy())?;
                if !full.is_file() {
                    bail!("Upload path is not a file");
                }
                Ok(full)
            })
            .collect::<Result<Vec<_>>>()?;
        let mut inner = self.lock()?;
        let session = inner.session(id)?;
        let document = inner.call(Some(&session), "DOM.getDocument", json!({}))?;
        let root = document
            .pointer("/root/nodeId")
            .context("Chrome DOM has no root node")?;
        let node = inner.call(
            Some(&session),
            "DOM.querySelector",
            json!({"nodeId":root,"selector":selector}),
        )?["nodeId"]
            .as_u64()
            .filter(|v| *v > 0)
            .context("Upload field was not found")?;
        inner.call(
            Some(&session),
            "DOM.setFileInputFiles",
            json!({"nodeId":node,"files":files}),
        )?;
        Ok(())
    }
    /// Explicit, scoped same-origin download. Chrome's automatic downloads remain
    /// denied; this avoids a global download directory leaking across chats.
    pub fn download(
        &self,
        id: &str,
        url: &str,
        destination: &Path,
        cwd: &Path,
        private_root: &Path,
    ) -> Result<PathBuf> {
        let url = safe_url(url)?;
        let url = reqwest::Url::parse(&url)?;
        let file = crate::tools::resolve(cwd, private_root, &destination.to_string_lossy())?;
        let cookie = {
            let mut inner = self.lock()?;
            let info = inner.info(id)?;
            let origin = reqwest::Url::parse(&info.url)?;
            if origin.origin() != url.origin() {
                bail!("Managed browser downloads must come from the current page's origin");
            }
            let session = inner.session(id)?;
            let result = inner.call(
                Some(&session),
                "Network.getCookies",
                json!({"urls":[url.as_str()]}),
            )?;
            result["cookies"]
                .as_array()
                .map(|cookies| {
                    cookies
                        .iter()
                        .filter_map(|cookie| {
                            Some(format!(
                                "{}={}",
                                cookie["name"].as_str()?,
                                cookie["value"].as_str()?
                            ))
                        })
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default()
        };
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut request = client.get(url);
        if !cookie.is_empty() {
            request = request.header(reqwest::header::COOKIE, cookie);
        }
        let response = request.send()?;
        if !response.status().is_success() {
            bail!("Download failed with HTTP {}", response.status().as_u16());
        }
        let mut bytes = Vec::new();
        response
            .take(64 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > 64 * 1024 * 1024 {
            bail!("Download exceeds 64 MiB");
        }
        let parent = file.parent().context("Download path has no parent")?;
        fs::create_dir_all(parent)?;
        let temporary = parent.join(format!(".scoria-download-{}", uuid::Uuid::new_v4()));
        fs::write(&temporary, bytes)?;
        if let Err(error) = fs::rename(&temporary, &file) {
            let _ = fs::remove_file(temporary);
            return Err(error.into());
        }
        Ok(file)
    }
    pub fn events(&self) -> Result<Vec<Value>> {
        Ok(self.lock()?.events.drain(..).collect())
    }
    pub fn shutdown(&self) -> Result<()> {
        let mut inner = self.lock()?;
        let _ = inner.call(None, "Browser.close", json!({}));
        if let Some(child) = inner.child.take() {
            child.wait_gracefully()?;
        }
        Ok(())
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

impl Inner {
    fn session(&self, id: &str) -> Result<String> {
        Ok(self
            .tabs
            .get(id)
            .context("Unknown browser tab")?
            .session
            .clone())
    }
    fn reference(&self, id: &str, reference: &str) -> Result<(i64, usize, String)> {
        self.tabs
            .get(id)
            .context("Unknown browser tab")?
            .refs
            .get(reference)
            .cloned()
            .context("Stale or unknown browser reference; read the page again")
    }
    fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let mut message = json!({"id":id,"method":method,"params":params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.socket
            .send(Message::Text(message.to_string().into()))
            .context("Send browser DevTools command")?;
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        loop {
            if Instant::now() > deadline {
                bail!("Browser command timed out: {method}");
            }
            match self.read_message()? {
                Some(value) if value["id"].as_u64() == Some(id) => {
                    if let Some(error) = value.get("error") {
                        bail!(
                            "Browser {method}: {}",
                            error["message"].as_str().unwrap_or("protocol error")
                        );
                    }
                    return Ok(value.get("result").cloned().unwrap_or(Value::Null));
                }
                Some(value) => self.event(value),
                None => {}
            }
        }
    }
    fn event(&mut self, event: Value) {
        self.proof_event(&event);
        while self.events.len() >= 512 {
            self.events.pop_front();
        }
        self.events.push_back(event);
    }
    fn read_message(&mut self) -> Result<Option<Value>> {
        if let Some(policy) = &self.proof {
            policy.check()?;
        }
        match self.socket.read() {
            Ok(Message::Text(text)) => Ok(Some(
                serde_json::from_str(&text).context("Chrome sent malformed DevTools JSON")?,
            )),
            Ok(Message::Ping(bytes)) => {
                self.socket.send(Message::Pong(bytes))?;
                Ok(None)
            }
            Ok(Message::Close(_)) => bail!("Owned Chrome browser closed its connection"),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(error))
                if [std::io::ErrorKind::TimedOut, std::io::ErrorKind::WouldBlock]
                    .contains(&error.kind()) =>
            {
                Ok(None)
            }
            Err(error) => Err(error).context("Read browser DevTools connection"),
        }
    }
    fn evaluate(
        &mut self,
        id: &str,
        expression: &str,
        context: Option<i64>,
        by_value: bool,
    ) -> Result<Value> {
        let session = self.session(id)?;
        let mut params = json!({"expression":expression,"returnByValue":by_value,"awaitPromise":true,"userGesture":true});
        if let Some(context) = context {
            params["contextId"] = json!(context);
        }
        let result = self.call(Some(&session), "Runtime.evaluate", params)?;
        if let Some(exception) = result.get("exceptionDetails") {
            bail!(
                "Browser evaluation failed: {}",
                exception
                    .pointer("/exception/description")
                    .and_then(Value::as_str)
                    .or_else(|| exception["text"].as_str())
                    .unwrap_or("JavaScript exception")
            );
        }
        if by_value {
            Ok(result
                .pointer("/result/value")
                .cloned()
                .unwrap_or(Value::Null))
        } else {
            Ok(result["result"].clone())
        }
    }
    fn navigate(&mut self, id: &str, url: &str) -> Result<()> {
        let session = self.session(id)?;
        self.tabs
            .get_mut(id)
            .context("Unknown browser tab")?
            .refs
            .clear();
        let result = self.call(Some(&session), "Page.navigate", json!({"url":url}))?;
        if let Some(error) = result.get("errorText").and_then(Value::as_str) {
            bail!("Browser navigation failed: {error}");
        }
        if let Some(loader) = result.get("loaderId").and_then(Value::as_str) {
            self.wait_load(&session, loader)?;
        } else {
            self.wait_ready(id)?;
        }
        Ok(())
    }
    fn wait_load(&mut self, session: &str, loader: &str) -> Result<()> {
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        loop {
            if self.events.iter().any(|event| {
                event["sessionId"] == session
                    && event["method"] == "Page.lifecycleEvent"
                    && event["params"]["loaderId"] == loader
                    && ["load", "networkIdle"]
                        .contains(&event["params"]["name"].as_str().unwrap_or(""))
            }) {
                return Ok(());
            }
            if Instant::now() > deadline {
                bail!("Browser page did not finish loading within 15 seconds");
            }
            if let Some(event) = self.read_message()? {
                self.event(event);
            }
        }
    }
    fn wait_ready(&mut self, id: &str) -> Result<()> {
        let deadline = Instant::now() + COMMAND_TIMEOUT;
        while Instant::now() < deadline {
            match self.evaluate(id, "document.readyState", None, true) {
                Ok(value) if value == "complete" || value == "interactive" => return Ok(()),
                _ => thread::sleep(Duration::from_millis(25)),
            }
        }
        bail!("Browser document is not ready")
    }
    fn info(&mut self, id: &str) -> Result<TabInfo> {
        let session = self.session(id)?;
        let state = self.evaluate(id, "({url:location.href,title:document.title})", None, true)?;
        let history = self.call(Some(&session), "Page.getNavigationHistory", json!({}))?;
        let index = history["currentIndex"].as_i64().unwrap_or(0);
        let total = history["entries"].as_array().map(Vec::len).unwrap_or(0) as i64;
        let tab = self.tabs.get_mut(id).context("Unknown browser tab")?;
        tab.info.url = state["url"].as_str().unwrap_or("about:blank").into();
        tab.info.title = state["title"].as_str().unwrap_or("").into();
        tab.info.can_go_back = index > 0;
        tab.info.can_go_forward = index + 1 < total;
        Ok(tab.info.clone())
    }
    fn history(&mut self, id: &str, step: i64) -> Result<TabInfo> {
        let session = self.session(id)?;
        let history = self.call(Some(&session), "Page.getNavigationHistory", json!({}))?;
        let next = history["currentIndex"].as_i64().unwrap_or(0) + step;
        let entries = history["entries"]
            .as_array()
            .context("Chrome did not return navigation history")?;
        if next < 0 || next >= entries.len() as i64 {
            return self.info(id);
        }
        self.call(
            Some(&session),
            "Page.navigateToHistoryEntry",
            json!({"entryId":entries[next as usize]["id"]}),
        )?;
        thread::sleep(Duration::from_millis(50));
        self.wait_ready(id)?;
        self.info(id)
    }
    fn insert_text(&mut self, id: &str, text: &str) -> Result<()> {
        let session = self.session(id)?;
        self.call(Some(&session), "Input.insertText", json!({"text":text}))?;
        Ok(())
    }
    fn mouse(
        &mut self,
        id: &str,
        kind: &str,
        x: f64,
        y: f64,
        button: &str,
        click_count: u32,
    ) -> Result<()> {
        if !["mouseMoved", "mousePressed", "mouseReleased"].contains(&kind)
            || !["none", "left", "right", "middle"].contains(&button)
            || !x.is_finite()
            || !y.is_finite()
            || click_count > 3
        {
            bail!("Invalid browser mouse event");
        }
        let tab = self.tabs.get(id).context("Unknown browser tab")?;
        if x < 0.0 || y < 0.0 || x > f64::from(tab.info.width) || y > f64::from(tab.info.height) {
            bail!("Browser mouse point is outside the viewport");
        }
        let session = tab.session.clone();
        self.call(
            Some(&session),
            "Input.dispatchMouseEvent",
            json!({"type":kind,"x":x,"y":y,"button":button,"clickCount":click_count}),
        )?;
        Ok(())
    }
}

#[cfg(test)]
fn handshake_devtools(
    stream: TcpStream,
    endpoint: &str,
    timeout: Duration,
) -> Result<WebSocket<TcpStream>> {
    handshake_devtools_controlled(stream, endpoint, timeout, None)
}
fn handshake_devtools_controlled(
    stream: TcpStream,
    endpoint: &str,
    timeout: Duration,
    control: Option<&crate::proof_io::Control>,
) -> Result<WebSocket<TcpStream>> {
    use tungstenite::HandshakeError;
    if timeout.is_zero() {
        bail!("Chrome DevTools handshake timed out");
    }
    stream.set_read_timeout(Some(timeout.min(Duration::from_millis(250))))?;
    stream.set_write_timeout(Some(timeout))?;
    let started = Instant::now();
    let mut result = tungstenite::client(endpoint, stream);
    loop {
        if let Some(control) = control {
            control.check()?;
        }
        match result {
            Ok((mut socket, _)) => {
                socket
                    .get_mut()
                    .set_read_timeout(Some(Duration::from_millis(250)))?;
                socket
                    .get_mut()
                    .set_write_timeout(Some(Duration::from_secs(5)))?;
                return Ok(socket);
            }
            Err(HandshakeError::Interrupted(handshake)) => {
                if started.elapsed() >= timeout {
                    bail!("Chrome DevTools handshake timed out");
                }
                result = handshake.handshake();
            }
            Err(HandshakeError::Failure(error)) => {
                return Err(anyhow::anyhow!(
                    "Connect to owned Chrome DevTools socket: {error}"
                ));
            }
        }
    }
}

fn stop_child(child: &mut Child) {
    if child.try_wait().ok().flatten().is_some() {
        let _ = child.wait();
        return;
    }
    #[cfg(unix)]
    {
        if let Ok(pid) = i32::try_from(child.id()) {
            let _ = nix::sys::signal::killpg(
                nix::unistd::Pid::from_raw(pid),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod handshake_tests {
    use super::*;
    use std::{io::Write, net::TcpListener};

    #[test]
    fn delayed_upgrade_resumes_instead_of_restarting_the_handshake() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(600));
            let mut socket = tungstenite::accept(stream).unwrap();
            socket.send(Message::Text("ready".into())).unwrap();
        });
        let stream = TcpStream::connect(address).unwrap();
        let started = Instant::now();
        let mut socket = handshake_devtools(
            stream,
            &format!("ws://{address}/devtools/browser/fixture"),
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(started.elapsed() >= Duration::from_millis(500));
        assert_eq!(socket.read().unwrap().into_text().unwrap(), "ready");
        server.join().unwrap();
    }
    #[test]
    fn stalled_upgrade_obeys_its_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            thread::sleep(Duration::from_millis(500));
        });
        let started = Instant::now();
        let result = handshake_devtools(
            TcpStream::connect(address).unwrap(),
            &format!("ws://{address}/fixture"),
            Duration::from_millis(100),
        );
        assert!(result.unwrap_err().to_string().contains("timed out"));
        assert!(started.elapsed() < Duration::from_millis(400));
        server.join().unwrap();
    }
    #[test]
    fn refused_upgrade_fails_without_retrying_or_connecting_again() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut input = [0u8; 4096];
            assert!(stream.read(&mut input).unwrap() > 0);
            stream
                .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
        });
        let result = handshake_devtools(
            TcpStream::connect(address).unwrap(),
            &format!("ws://{address}/fixture"),
            Duration::from_secs(2),
        );
        assert!(result.unwrap_err().to_string().contains("403"));
        server.join().unwrap();
    }
}
