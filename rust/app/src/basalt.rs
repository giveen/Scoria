//! Basalt discovery and HTTP control. Only children launched by this manager are stopped.
use crate::store::Store;
use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const MAX_LOGS: usize = 40;
type OwnedStates = Mutex<Vec<Weak<Mutex<State>>>>;
static OWNED: OnceLock<OwnedStates> = OnceLock::new();
static CLOSING: AtomicBool = AtomicBool::new(false);
fn owned() -> &'static OwnedStates {
    OWNED.get_or_init(Mutex::default)
}
/// Stop admission synchronously; joining/reaping belongs on the quit worker.
pub fn prepare_shutdown() -> Shutdown {
    CLOSING.store(true, Ordering::Release);
    Shutdown
}
pub struct Shutdown;
impl Shutdown {
    pub fn finish(self) {
        let states = {
            let mut registry = owned().lock().unwrap_or_else(|error| error.into_inner());
            let states = registry
                .iter()
                .filter_map(Weak::upgrade)
                .collect::<Vec<_>>();
            registry.clear();
            states
        };
        for state in states {
            let child = {
                let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
                state.generation = state.generation.wrapping_add(1);
                state.state = "stopped".into();
                state.child.take()
            };
            let _ = reap_owned(child);
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigMeta {
    pub file: PathBuf,
    pub name: String,
    pub address: String,
    pub host: String,
    pub port: u16,
    pub models_count: usize,
    pub max_context: u64,
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|v| v.parse().ok()))
}

pub fn read_config_meta(file: &Path) -> Result<Option<ConfigMeta>> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("Read Basalt config"),
    };
    let data: Value = match serde_json::from_slice(&bytes) {
        Ok(value) => value,
        Err(_) => return Ok(None),
    };
    if !data.is_object() || (!data["models"].is_array() && !data["server"].is_object()) {
        return Ok(None);
    }
    let host = data
        .pointer("/server/host")
        .and_then(Value::as_str)
        .unwrap_or("127.0.0.1")
        .trim();
    let host = if host.is_empty() { "127.0.0.1" } else { host };
    let connect_host = if ["0.0.0.0", "::"].contains(&host) {
        "127.0.0.1"
    } else {
        host
    };
    let port = data
        .pointer("/server/port")
        .and_then(number)
        .filter(|v| *v != 0.0)
        .unwrap_or(8080.0);
    if !port.is_finite() || port.fract() != 0.0 || !(1.0..=65535.0).contains(&port) {
        bail!("Basalt config port must be between 1 and 65535");
    }
    let models = data["models"].as_array();
    let max_context = models
        .map(|models| {
            models
                .iter()
                .filter_map(|model| {
                    let preferred = model
                        .get("max-context")
                        .filter(|value| **value != json!(0) && !value.is_null());
                    preferred
                        .or_else(|| model.get("context"))
                        .and_then(number)
                        .filter(|v| v.is_finite() && *v >= 0.0)
                        .map(|v| v as u64)
                })
                .max()
                .unwrap_or(0)
        })
        .unwrap_or(0);
    let connect_host = if connect_host.contains(':') && !connect_host.starts_with('[') {
        format!("[{connect_host}]")
    } else {
        connect_host.to_owned()
    };
    Ok(Some(ConfigMeta {
        file: file.to_path_buf(),
        name: file
            .file_name()
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default(),
        address: format!("http://{connect_host}:{}", port as u16),
        host: host.to_owned(),
        port: port as u16,
        models_count: models.map(Vec::len).unwrap_or(0),
        max_context,
    }))
}

pub fn scan_configs(dir: &Path) -> Result<Vec<ConfigMeta>> {
    let mut found = Vec::new();
    for folder in [dir.to_path_buf(), dir.join("configs")] {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error)
                if [
                    std::io::ErrorKind::NotFound,
                    std::io::ErrorKind::PermissionDenied,
                ]
                .contains(&error.kind()) =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if !entry.file_type()?.is_file()
                || !name.ends_with(".json")
                || name.ends_with(".totals.json")
            {
                continue;
            }
            if let Some(meta) = read_config_meta(&entry.path())? {
                found.push(meta);
            }
        }
    }
    found.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(found)
}

pub fn exe_path(dir: &Path) -> Option<PathBuf> {
    let binary = if cfg!(windows) {
        "basalt.exe"
    } else {
        "basalt"
    };
    let mut paths = vec![
        dir.join("bin").join(binary),
        dir.join("build/bin").join(binary),
        dir.join(binary),
    ];
    if cfg!(windows) {
        paths.extend([dir.join("bin/basalt.cmd"), dir.join("basalt.cmd")]);
    }
    paths.into_iter().find(|path| path.is_file())
}

pub fn parse_prometheus(text: &str) -> Value {
    let mut sums = BTreeMap::<&str, f64>::new();
    let mut maxima = BTreeMap::<&str, f64>::new();
    let mut count = 0;
    for line in text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let end = line
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
            .unwrap_or(line.len());
        let name = &line[..end];
        if name.is_empty()
            || !name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == ':')
        {
            continue;
        }
        let mut rest = &line[end..];
        if rest.starts_with('{') {
            let Some(end) = rest.find('}') else {
                continue;
            };
            rest = &rest[end + 1..];
        }
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let parts: Vec<_> = rest.split_whitespace().collect();
        if parts.is_empty() || parts.len() > 2 {
            continue;
        }
        let Ok(value) = parts[0].parse::<f64>() else {
            continue;
        };
        if !value.is_finite() {
            continue;
        }
        count += 1;
        *sums.entry(name).or_default() += value;
        maxima
            .entry(name)
            .and_modify(|max| *max = max.max(value))
            .or_insert(value);
    }
    let get = |name| sums.get(name).copied().map_or(Value::Null, |v| json!(v));
    let max = |name| maxima.get(name).copied().map_or(Value::Null, |v| json!(v));
    let ttft = match (
        sums.get("basalt_time_to_first_token_seconds_sum"),
        sums.get("basalt_time_to_first_token_seconds_count"),
    ) {
        (Some(sum), Some(count)) if *count > 0.0 => json!(sum / count * 1000.0),
        _ => Value::Null,
    };
    json!({"sampleCount":count,"decodeTps":get("basalt_decode_tokens_per_second"),"prefillTps":get("basalt_prefill_tokens_per_second"),"running":get("basalt_requests_running"),"waiting":get("basalt_requests_waiting"),"promptTokens":get("basalt_prompt_tokens_total"),"genTokens":get("basalt_generation_tokens_total"),"prefixHitTokens":get("basalt_prefix_cache_hit_tokens_total"),"cacheParked":get("basalt_conversation_cache_parked"),"cacheBytes":get("basalt_conversation_cache_bytes"),"gpuMemUsedBytes":get("basalt_gpu_memory_used_bytes"),"gpuMemTotalBytes":get("basalt_gpu_memory_total_bytes"),"gpuUtilRatio":max("basalt_gpu_utilization_ratio"),"gpuTempC":max("basalt_gpu_temperature_celsius"),"gpuPowerWatts":get("basalt_gpu_power_watts"),"ramUsedBytes":get("basalt_ram_used_bytes"),"ramTotalBytes":get("basalt_ram_total_bytes"),"ttftAvgMs":ttft})
}

#[derive(Default)]
struct State {
    dir: String,
    config: String,
    child: Option<Child>,
    state: String,
    address: String,
    error: String,
    logs: VecDeque<String>,
    generation: u64,
}

pub struct BasaltManager {
    store: Store,
    inner: Arc<Mutex<State>>,
    operations: Mutex<()>,
    revision: Arc<AtomicU64>,
}

impl BasaltManager {
    pub fn new(store: Store) -> Result<Self> {
        let saved = store.read("basalt")?.unwrap_or(Value::Null);
        let state = State {
            dir: saved["dir"].as_str().unwrap_or("").trim().into(),
            config: saved["config"].as_str().unwrap_or("").trim().into(),
            state: "stopped".into(),
            ..State::default()
        };
        let inner = Arc::new(Mutex::new(state));
        {
            let mut registry = owned()
                .lock()
                .map_err(|_| anyhow::anyhow!("Basalt registry lock poisoned"))?;
            registry.retain(|state| state.strong_count() > 0);
            registry.push(Arc::downgrade(&inner));
        }
        Ok(Self {
            store,
            inner,
            operations: Mutex::new(()),
            revision: Arc::new(AtomicU64::new(0)),
        })
    }
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    fn inspect(&self) -> Result<Value> {
        let state = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
        let dir = state.dir.clone();
        let mut config = state.config.clone();
        let address = state.address.clone();
        drop(state);
        let path = Path::new(&dir);
        let binary = if dir.is_empty() { None } else { exe_path(path) };
        let configs = if dir.is_empty() {
            Vec::new()
        } else {
            scan_configs(path)?
        };
        if !config.is_empty() && !Path::new(&config).is_absolute() && !dir.is_empty() {
            config = path.join(&config).to_string_lossy().into_owned();
        }
        let selected = if config.is_empty() {
            None
        } else {
            read_config_meta(Path::new(&config))?
        }
        .or_else(|| configs.first().cloned());
        Ok(
            json!({"dir":dir,"hasBinary":binary.is_some(),"binary":binary.map(|p|p.to_string_lossy().into_owned()).unwrap_or_default(),"configs":configs,"config":selected.as_ref().map(|m|m.file.to_string_lossy().into_owned()).unwrap_or(config),"address":selected.as_ref().map(|m|m.address.clone()).unwrap_or(address),"selected":selected}),
        )
    }
    pub fn status(&self) -> Result<Value> {
        let mut result = self.inspect()?;
        let state = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
        result["state"] = json!(state.state);
        result["running"] = json!(state.state == "running");
        result["starting"] = json!(state.state == "starting");
        result["pid"] = json!(state.child.as_ref().map(Child::id).unwrap_or(0));
        result["error"] = json!(state.error);
        result["logs"] = json!(
            state
                .logs
                .iter()
                .skip(state.logs.len().saturating_sub(12))
                .collect::<Vec<_>>()
        );
        if ["running", "starting"].contains(&state.state.as_str()) {
            result["address"] = json!(state.address);
        }
        Ok(result)
    }
    pub fn set_paths(&self, dir: Option<&str>, config: Option<&str>) -> Result<Value> {
        let _operation = self
            .operations
            .lock()
            .map_err(|_| anyhow::anyhow!("Basalt operation lock poisoned"))?;
        {
            let mut state = self
                .inner
                .lock()
                .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
            if let Some(dir) = dir {
                state.dir = dir.trim().into();
            }
            if let Some(config) = config {
                state.config = config.trim().into();
            }
        }
        let info = self.inspect()?;
        let mut state = self
            .inner
            .lock()
            .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
        if state.config.is_empty() {
            state.config = info["config"].as_str().unwrap_or("").into();
        }
        self.store
            .write("basalt", &json!({"dir":state.dir,"config":state.config}))?;
        drop(state);
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.status()
    }
    fn address(&self, address: &str) -> Result<String> {
        let address = if address.trim().is_empty() {
            self.inner
                .lock()
                .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?
                .address
                .clone()
        } else {
            address.trim().trim_end_matches('/').into()
        };
        if address.is_empty() {
            bail!("no-address");
        }
        let url = reqwest::Url::parse(&address).context("Invalid Basalt address")?;
        if !["http", "https"].contains(&url.scheme())
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            bail!("Basalt address must be HTTP(S) without credentials, query or fragment");
        }
        Ok(address)
    }
    fn request_json(
        &self,
        address: &str,
        route: &str,
        body: Option<Value>,
        timeout: Duration,
    ) -> Result<Value> {
        let target = match self.address(address) {
            Ok(value) => value,
            Err(error) => return Ok(json!({"ok":false,"error":error.to_string()})),
        };
        let result = (|| -> Result<Value> {
            let client = Client::builder()
                .no_proxy()
                .timeout(timeout)
                .redirect(reqwest::redirect::Policy::none())
                .build()?;
            let request = match body {
                Some(body) => client.post(format!("{target}{route}")).json(&body),
                None => client.get(format!("{target}{route}")),
            }
            .header("Accept", "application/json");
            let mut response = request.send()?;
            let status = response.status();
            let mut bytes = Vec::new();
            response
                .by_ref()
                .take(16 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 16 * 1024 * 1024 {
                bail!("Basalt response exceeds 16 MiB");
            }
            let data: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            if !status.is_success() {
                return Ok(
                    json!({"ok":false,"status":status.as_u16(),"error":data.pointer("/error/message").and_then(Value::as_str).map(str::to_owned).unwrap_or_else(||format!("HTTP {}",status.as_u16())),"data":data}),
                );
            }
            Ok(json!({"ok":true,"address":target,"data":data}))
        })();
        Ok(result
            .unwrap_or_else(|error| json!({"ok":false,"address":target,"error":error.to_string()})))
    }
    pub fn server_status(&self, address: &str) -> Result<Value> {
        self.request_json(address, "/v1/status", None, Duration::from_secs(3))
    }
    pub fn load_model(&self, address: &str, model: Option<&str>) -> Result<Value> {
        self.request_json(
            address,
            "/v1/load",
            Some(
                model
                    .filter(|v| !v.is_empty())
                    .map(|m| json!({"model":m}))
                    .unwrap_or_else(|| json!({})),
            ),
            Duration::from_secs(120),
        )
    }
    pub fn unload_model(&self, address: &str, model: Option<&str>) -> Result<Value> {
        self.request_json(
            address,
            "/v1/unload",
            Some(
                model
                    .filter(|v| !v.is_empty())
                    .map(|m| json!({"model":m}))
                    .unwrap_or_else(|| json!({})),
            ),
            Duration::from_secs(15),
        )
    }
    pub fn set_vram(&self, address: &str, reserve_mib: Option<f64>) -> Result<Value> {
        if reserve_mib.is_some_and(|v| !v.is_finite()) {
            return Ok(json!({"ok":false,"error":"invalid-vram"}));
        }
        self.request_json(
            address,
            "/v1/vram",
            Some(json!({"reserve_mib":reserve_mib.map(|v|v.max(0.0).round())})),
            Duration::from_secs(10),
        )
    }
    pub fn tokenize(&self, address: &str, content: &str) -> Result<Value> {
        let result = self.request_json(
            address,
            "/tokenize",
            Some(json!({"content":content})),
            Duration::from_secs(3),
        )?;
        match result
            .pointer("/data/tokens")
            .and_then(Value::as_array)
            .filter(|_| result["ok"] == true)
        {
            Some(tokens) => Ok(json!({"ok":true,"count":tokens.len()})),
            None => Ok(
                json!({"ok":false,"error":result.get("error").cloned().unwrap_or_else(||json!("tokenize-failed"))}),
            ),
        }
    }
    pub fn metrics(&self, address: &str) -> Result<Value> {
        let target = match self.address(address) {
            Ok(value) => value,
            Err(error) => return Ok(json!({"ok":false,"error":error.to_string()})),
        };
        let result = (|| -> Result<Value> {
            let response = Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(3))
                .redirect(reqwest::redirect::Policy::none())
                .build()?
                .get(format!("{target}/metrics?format=prometheus"))
                .header("Accept", "text/plain; version=0.0.4, text/plain")
                .send()?;
            if !response.status().is_success() {
                bail!("HTTP {}", response.status().as_u16());
            }
            let mut bytes = Vec::new();
            response.take(4 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
            if bytes.len() > 4 * 1024 * 1024 {
                bail!("Basalt metrics exceed 4 MiB");
            }
            let text = String::from_utf8(bytes).context("Basalt metrics are not UTF-8")?;
            Ok(json!({"ok":true,"address":target,"metrics":parse_prometheus(&text)}))
        })();
        Ok(result
            .unwrap_or_else(|error| json!({"ok":false,"address":target,"error":error.to_string()})))
    }
    pub fn launch(&self) -> Result<Value> {
        let _operation = self
            .operations
            .lock()
            .map_err(|_| anyhow::anyhow!("Basalt operation lock poisoned"))?;
        let info = self.inspect()?;
        let binary = info["binary"].as_str().unwrap_or("");
        let config = info["config"].as_str().unwrap_or("");
        let error = if !info["hasBinary"].as_bool().unwrap_or(false) {
            Some(format!(
                "Basalt binary not found in {} (expected bin/basalt).",
                info["dir"].as_str().unwrap_or("(no directory)")
            ))
        } else if config.is_empty() || !Path::new(config).is_file() {
            Some("Select a valid Basalt config.json file before launching.".into())
        } else {
            None
        };
        if let Some(error) = error {
            let mut state = self
                .inner
                .lock()
                .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
            state.state = "error".into();
            state.error = error;
            drop(state);
            return self.status();
        }
        self.stop_child()?;
        let mut command = Command::new(binary);
        command
            .args(["serve", "--config", config])
            .current_dir(info["dir"].as_str().unwrap_or("."))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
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
        // Serialize only the spawn/registration boundary with shutdown. Slow
        // inspect/stop work runs before this lock; quit waits on its worker.
        let spawning = owned()
            .lock()
            .map_err(|_| anyhow::anyhow!("Basalt registry lock poisoned"))?;
        if CLOSING.load(Ordering::Acquire) {
            bail!("Basalt is shutting down");
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(error) => {
                let mut state = self
                    .inner
                    .lock()
                    .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
                state.state = "error".into();
                state.error = error.to_string();
                drop(state);
                return self.status();
            }
        };
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let generation = {
            let mut state = self
                .inner
                .lock()
                .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
            state.generation = state.generation.wrapping_add(1);
            state.child = Some(child);
            state.state = "starting".into();
            state.address = info["address"]
                .as_str()
                .unwrap_or("http://127.0.0.1:8080")
                .into();
            state.error.clear();
            state.logs.clear();
            state.generation
        };
        drop(spawning);
        if let Some(stdout) = stdout {
            log_reader(
                stdout,
                Arc::downgrade(&self.inner),
                self.revision.clone(),
                generation,
            );
        }
        if let Some(stderr) = stderr {
            log_reader(
                stderr,
                Arc::downgrade(&self.inner),
                self.revision.clone(),
                generation,
            );
        }
        monitor(
            Arc::downgrade(&self.inner),
            self.revision.clone(),
            generation,
        );
        self.revision.fetch_add(1, Ordering::AcqRel);
        self.status()
    }
    fn stop_child(&self) -> Result<()> {
        let child = {
            let mut state = self
                .inner
                .lock()
                .map_err(|_| anyhow::anyhow!("Basalt state lock poisoned"))?;
            state.generation = state.generation.wrapping_add(1);
            state.state = "stopped".into();
            state.child.take()
        };
        reap_owned(child)?;
        self.revision.fetch_add(1, Ordering::AcqRel);
        Ok(())
    }
    pub fn stop(&self) -> Result<Value> {
        let _operation = self
            .operations
            .lock()
            .map_err(|_| anyhow::anyhow!("Basalt operation lock poisoned"))?;
        self.stop_child()?;
        self.status()
    }
}
fn reap_owned(child: Option<Child>) -> Result<()> {
    if let Some(mut child) = child
        && child.try_wait()?.is_none()
    {
        signal_child(&mut child, false);
        let deadline = Instant::now() + Duration::from_secs(3);
        while child.try_wait()?.is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        if child.try_wait()?.is_none() {
            signal_child(&mut child, true);
            let _ = child.kill();
        }
        child.wait()?;
    }
    Ok(())
}

impl Drop for BasaltManager {
    fn drop(&mut self) {
        let _ = self.stop_child();
    }
}

fn signal_child(child: &mut Child, force: bool) {
    #[cfg(unix)]
    {
        // Target only the process group created for this exact child.
        let result = i32::try_from(child.id()).ok().and_then(|pid| {
            nix::sys::signal::killpg(
                nix::unistd::Pid::from_raw(pid),
                if force {
                    nix::sys::signal::Signal::SIGKILL
                } else {
                    nix::sys::signal::Signal::SIGTERM
                },
            )
            .ok()
        });
        if result.is_none() {
            let _ = child.kill();
        }
    }
    #[cfg(windows)]
    {
        let mut command = Command::new("taskkill");
        command.args(["/PID", &child.id().to_string(), "/T"]);
        if force {
            command.arg("/F");
        }
        let _ = command.stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = force;
        let _ = child.kill();
    }
}

fn log_reader(
    reader: impl Read + Send + 'static,
    state: Weak<Mutex<State>>,
    revision: Arc<AtomicU64>,
    generation: u64,
) {
    thread::spawn(move || {
        for line in BufReader::new(reader).lines() {
            let Ok(line) = line else {
                break;
            };
            if line.is_empty() {
                continue;
            }
            let Some(state) = state.upgrade() else {
                break;
            };
            let Ok(mut state) = state.lock() else {
                break;
            };
            if state.generation != generation {
                break;
            }
            while state.logs.len() >= MAX_LOGS {
                state.logs.pop_front();
            }
            state.logs.push_back(line.chars().take(8192).collect());
            revision.fetch_add(1, Ordering::AcqRel);
        }
    });
}

fn monitor(state: Weak<Mutex<State>>, revision: Arc<AtomicU64>, generation: u64) {
    thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(90);
        let client = match Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .redirect(reqwest::redirect::Policy::none())
            .build()
        {
            Ok(client) => client,
            Err(_) => return,
        };
        loop {
            thread::sleep(Duration::from_millis(400));
            let Some(inner) = state.upgrade() else {
                break;
            };
            let (address, starting) = {
                let Ok(mut state) = inner.lock() else {
                    break;
                };
                if state.generation != generation {
                    break;
                }
                let Some(child) = state.child.as_mut() else {
                    break;
                };
                match child.try_wait() {
                    Ok(Some(status)) => {
                        state.child = None;
                        let failure = state.state == "starting"
                            || (state.state == "running" && !status.success());
                        if failure {
                            state.state = "error".into();
                            state.error = format!(
                                "Basalt exited ({status}):\n{}",
                                state
                                    .logs
                                    .iter()
                                    .skip(state.logs.len().saturating_sub(3))
                                    .cloned()
                                    .collect::<Vec<_>>()
                                    .join("\n")
                            );
                        } else if state.state != "error" {
                            state.state = "stopped".into();
                        }
                        revision.fetch_add(1, Ordering::AcqRel);
                        break;
                    }
                    Err(error) => {
                        state.state = "error".into();
                        state.error = error.to_string();
                        revision.fetch_add(1, Ordering::AcqRel);
                        break;
                    }
                    Ok(None) => {}
                }
                if state.state == "starting" && Instant::now() >= deadline {
                    state.state = "error".into();
                    state.error = format!("Timed out waiting for Basalt at {}", state.address);
                    revision.fetch_add(1, Ordering::AcqRel);
                }
                (state.address.clone(), state.state == "starting")
            };
            if starting
                && client
                    .get(format!("{address}/v1/models"))
                    .send()
                    .is_ok_and(|response| response.status().is_success())
            {
                let Ok(mut state) = inner.lock() else {
                    break;
                };
                if state.generation != generation {
                    break;
                }
                if state.state == "starting" {
                    state.state = "running".into();
                    state.error.clear();
                    revision.fetch_add(1, Ordering::AcqRel);
                }
            }
        }
    });
}
