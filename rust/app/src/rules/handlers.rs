//! Owned rule handlers. Approval belongs to the caller, never to handler JSON.
use crate::{
    commands::{self, Commands, FirstCapture, RawProcess},
    js_value, tools,
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub executable: String,
    pub args: Vec<String>,
}

/// Pure platform selection, with an explicit filesystem probe for source fixtures.
pub fn launcher(
    handler: &Value,
    windows: bool,
    env: &BTreeMap<String, String>,
    exists: impl Fn(&str) -> bool,
) -> Launch {
    let command = handler
        .get("command")
        .filter(|v| js_value::truthy(v))
        .map(js_value::string)
        .unwrap_or_default();
    if let Some(args) = handler["args"].as_array() {
        return Launch {
            executable: command,
            args: args.iter().map(js_value::string).collect(),
        };
    }
    let git = if windows && handler["shell"] != "powershell" {
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(|key| {
                env.get(*key).filter(|root| !root.is_empty()).map(|root| {
                    if *key == "LOCALAPPDATA" {
                        format!("{root}\\Programs")
                    } else {
                        root.clone()
                    }
                })
            })
            .map(|root| format!("{root}\\Git\\bin\\bash.exe"))
            .find(|path| exists(path))
    } else {
        None
    };
    if handler["shell"] == "powershell" || (windows && git.is_none()) {
        let path = format!(
            "{}\\PowerShell\\7\\pwsh.exe",
            env.get("ProgramFiles")
                .filter(|root| !root.is_empty())
                .map(String::as_str)
                .unwrap_or("C:\\Program Files")
        );
        let executable = if windows {
            if exists(&path) {
                path
            } else {
                "powershell.exe".into()
            }
        } else {
            "pwsh".into()
        };
        let mut args = vec![
            "-NoLogo".into(),
            "-NoProfile".into(),
            "-NonInteractive".into(),
        ];
        if windows {
            args.extend(["-ExecutionPolicy".into(), "Bypass".into()]);
        }
        args.extend([
            "-Command".into(),
            format!("{command}\nif ($global:LASTEXITCODE) {{ exit $global:LASTEXITCODE }}"),
        ]);
        return Launch { executable, args };
    }
    Launch {
        executable: if windows {
            git.expect("Git Bash checked")
        } else if handler["shell"] == "bash" && exists("/bin/bash") {
            "/bin/bash".into()
        } else {
            "/bin/sh".into()
        },
        args: vec!["-c".into(), command],
    }
}
fn identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}
/// Commands expand braced names only; HTTP follows the source's optional braces.
pub fn fill(text: &str, env: &BTreeMap<String, String>, http: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut at = 0;
    let mut start = 0;
    while at < bytes.len() {
        if bytes[at] != b'$' {
            at += 1;
            continue;
        }
        let token = at;
        let brace = bytes.get(at + 1) == Some(&b'{');
        let name = at + 1 + usize::from(brace);
        if (!brace && !http)
            || !bytes
                .get(name)
                .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        {
            at += 1;
            continue;
        }
        let mut end = name + 1;
        while bytes.get(end).is_some_and(|b| identifier(*b)) {
            end += 1;
        }
        if !http && bytes.get(end) != Some(&b'}') {
            at += 1;
            continue;
        }
        out.push_str(&text[start..token]);
        out.push_str(env.get(&text[name..end]).map(String::as_str).unwrap_or(""));
        at = end + usize::from(bytes.get(end) == Some(&b'}'));
        start = at;
    }
    out.push_str(&text[start..]);
    out
}
pub fn timeout(handler: &Value) -> f64 {
    let n = js_value::numeric(handler.get("timeout"))
        .filter(|v| !v.is_nan() && *v != 0.)
        .unwrap_or(600.);
    n.clamp(1., 3600.)
}
#[derive(Default, Clone)]
pub struct Options {
    pub cwd: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub approved: bool,
}
#[derive(Clone)]
pub struct Handlers {
    inner: Arc<State>,
}
struct State {
    home: PathBuf,
    private: PathBuf,
    env: BTreeMap<String, String>,
    commands: Commands,
    jobs: Mutex<BTreeMap<String, (uuid::Uuid, Arc<AtomicBool>)>>,
    stopping: AtomicBool,
    #[cfg(windows)]
    git_exists: Mutex<BTreeMap<String, bool>>,
}
impl Drop for State {
    fn drop(&mut self) {
        for (_, cancel) in self
            .jobs
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
        {
            cancel.store(true, Ordering::Release);
        }
    }
}
struct Lease {
    state: Arc<State>,
    id: String,
    owner: uuid::Uuid,
}
impl Drop for Lease {
    fn drop(&mut self) {
        let mut jobs = self
            .state
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if jobs
            .get(&self.id)
            .is_some_and(|(owner, _)| *owner == self.owner)
        {
            jobs.remove(&self.id);
        }
    }
}
impl Handlers {
    pub fn new(home: PathBuf, private: PathBuf) -> Result<Self> {
        Self::with_environment(
            home,
            private,
            std::env::vars_os()
                .map(|(key, value)| {
                    (
                        key.to_string_lossy().into_owned(),
                        value.to_string_lossy().into_owned(),
                    )
                })
                .collect(),
            commands::shared(),
        )
    }
    pub fn with_environment(
        home: PathBuf,
        private: PathBuf,
        env: BTreeMap<String, String>,
        commands: Commands,
    ) -> Result<Self> {
        ensure!(
            home.is_absolute() && private.is_absolute(),
            "Handler home and private root must be absolute"
        );
        let env = env
            .into_iter()
            .filter(|(key, _)| {
                let key = key.to_ascii_lowercase();
                !key.starts_with("electron_") && !key.starts_with("npm_")
            })
            .collect();
        Ok(Self {
            inner: Arc::new(State {
                home,
                private,
                env,
                commands,
                jobs: Mutex::new(BTreeMap::new()),
                stopping: AtomicBool::new(false),
                #[cfg(windows)]
                git_exists: Mutex::new(BTreeMap::new()),
            }),
        })
    }
    pub fn cancel(&self, id: &str) {
        if let Some((_, cancel)) = self
            .inner
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(id)
        {
            cancel.store(true, Ordering::Release);
        }
    }
    pub async fn shutdown(&self) {
        self.inner.stopping.store(true, Ordering::Release);
        for (_, cancel) in self
            .inner
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
        {
            cancel.store(true, Ordering::Release);
        }
        loop {
            if self
                .inner
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .is_empty()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
    /// Await this future to completion after cancellation; its process lease reaps children.
    pub async fn run(
        &self,
        id: &str,
        handler: &Value,
        input: &Value,
        options: Options,
        external: &AtomicBool,
    ) -> Result<Value> {
        ensure!(options.approved, "Rule handler execution was not approved");
        ensure!(
            !self.inner.stopping.load(Ordering::Acquire),
            "Rule handlers are shutting down"
        );
        let requested = options
            .cwd
            .as_deref()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(&self.inner.home);
        ensure!(requested.is_absolute(), "Handler folder must be absolute");
        ensure!(
            !tools::physical(&tools::lexical(requested))?
                .starts_with(tools::physical(&self.inner.private)?),
            "Application data is private and cannot run rule handlers"
        );
        if external.load(Ordering::Acquire) {
            return Ok(json!({"code":null,"stdout":"","stderr":"","cancelled":true}));
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let owner = uuid::Uuid::new_v4();
        // Unlike the source's map overwrite, duplicate live IDs cannot lose cancellation ownership.
        {
            let mut jobs = self
                .inner
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            ensure!(
                !self.inner.stopping.load(Ordering::Acquire),
                "Rule handlers are shutting down"
            );
            ensure!(
                !jobs.contains_key(id),
                "A rule handler with this ID is already running"
            );
            jobs.insert(id.into(), (owner, cancel.clone()));
        }
        let _lease = Lease {
            state: self.inner.clone(),
            id: id.into(),
            owner,
        };
        let operation = async {
            if handler["type"] == "http" {
                return self
                    .http(handler, input, options.cwd.as_deref(), &cancel)
                    .await;
            }
            if handler["type"] != "command" || !handler.get("command").is_some_and(js_value::truthy)
            {
                return Ok(
                    json!({"code":null,"stdout":"","stderr":"","error":format!("A {} is not run here",handler.get("type").filter(|v|js_value::truthy(v)).map(js_value::string).unwrap_or("handler".into()))}),
                );
            }
            let mut env = self.inner.env.clone();
            let dir = requested.to_string_lossy().into_owned();
            env.insert("CLAUDE_PROJECT_DIR".into(), dir.clone());
            env.insert("OPENGHOST_PROJECT_DIR".into(), dir);
            env.extend(options.env);
            let mut prepared = handler.clone();
            if !handler["args"].is_array() {
                prepared["command"] = json!(fill(
                    &handler
                        .get("command")
                        .map(js_value::string)
                        .unwrap_or("undefined".into()),
                    &env,
                    false
                ));
            }
            let how = launcher(&prepared, cfg!(windows), &self.inner.env, |path| {
                #[cfg(windows)]
                if path.ends_with("\\Git\\bin\\bash.exe") {
                    // Source caches Git Bash discovery, including an unavailable result.
                    return *self
                        .inner
                        .git_exists
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .entry(path.into())
                        .or_insert_with(|| Path::new(path).exists());
                }
                Path::new(path).exists()
            });
            self.inner
                .commands
                .capture(
                    RawProcess {
                        executable: how.executable.into(),
                        args: how
                            .args
                            .iter()
                            .map(|arg| OsString::from(fill(arg, &env, false)))
                            .collect(),
                        cwd: if requested.exists() {
                            requested.to_path_buf()
                        } else {
                            self.inner.home.clone()
                        },
                        environment: env
                            .into_iter()
                            .map(|(key, value)| (key.into(), value.into()))
                            .collect(),
                        input: js_value::json_stringify(input).into_bytes(),
                        seconds: timeout(handler),
                    },
                    true,
                    &cancel,
                )
                .await
        };
        tokio::pin!(operation);
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {result=&mut operation=>return result,_=tick.tick()=>{if external.load(Ordering::Acquire)||self.inner.stopping.load(Ordering::Acquire){cancel.store(true,Ordering::Release);}}}
        }
    }
    async fn http(
        &self,
        handler: &Value,
        input: &Value,
        cwd: Option<&Path>,
        cancel: &AtomicBool,
    ) -> Result<Value> {
        let started = Instant::now();
        let seconds = timeout(handler);
        let mut env = self.inner.env.clone();
        env.insert(
            "CLAUDE_PROJECT_DIR".into(),
            cwd.map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let allowed = handler["allowedEnvVars"].as_array();
        env.retain(|key, _| {
            allowed.is_some_and(|list| list.iter().any(|v| v.as_str() == Some(key)))
        });
        let mut object = vec![("Content-Type".to_owned(), "application/json".to_owned())];
        let entries: Vec<(String, Value)> = match &handler["headers"] {
            Value::Object(headers) => headers
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
            Value::Array(headers) => headers
                .iter()
                .enumerate()
                .map(|(key, value)| (key.to_string(), value.clone()))
                .collect(),
            Value::String(text) => text
                .encode_utf16()
                .enumerate()
                .map(|(key, value)| (key.to_string(), json!(String::from_utf16_lossy(&[value]))))
                .collect(),
            _ => Vec::new(),
        };
        for (key, value) in entries {
            // Assignment to an ordinary object's inherited __proto__ setter
            // with a string does not create a source request header.
            if key == "__proto__" {
                continue;
            }
            let value = fill(&js_value::string(&value), &env, true);
            if key == "Content-Type" {
                object[0].1 = value;
            } else {
                object.push((key, value));
            }
        }
        let request = async {
            let mut headers = reqwest::header::HeaderMap::new();
            for (key, value) in object {
                let name = reqwest::header::HeaderName::from_bytes(key.as_bytes())?;
                let bytes = value
                    .trim_matches([' ', '\t'])
                    .chars()
                    .map(|ch| u8::try_from(u32::from(ch)))
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                let value = reqwest::header::HeaderValue::from_bytes(&bytes)?;
                if let Some(old) = headers.get(&name) {
                    let mut joined = old.as_bytes().to_vec();
                    joined.extend_from_slice(b", ");
                    joined.extend_from_slice(value.as_bytes());
                    headers.insert(name, reqwest::header::HeaderValue::from_bytes(&joined)?);
                } else {
                    headers.insert(name, value);
                }
            }
            let url = reqwest::Url::parse(
                &handler
                    .get("url")
                    .map(js_value::string)
                    .unwrap_or("undefined".into()),
            )?;
            ensure!(
                url.username().is_empty() && url.password().is_none(),
                "Rule handler addresses cannot contain credentials"
            );
            let client = reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::custom(|attempt| {
                    if !attempt.url().username().is_empty() || attempt.url().password().is_some() {
                        attempt.error("Rule handler redirects cannot contain credentials")
                    } else if attempt.previous().len() >= 20 {
                        attempt.error("Too many rule handler redirects")
                    } else {
                        attempt.follow()
                    }
                }))
                .build()?;
            let mut response = client
                .post(url)
                .headers(headers)
                .body(js_value::json_stringify(input))
                .send()
                .await?;
            let status = response.status();
            let mut capture = FirstCapture::without_bom();
            // Retain only KEEP, but consume the complete response: a later transfer
            // failure must not turn an apparently valid retained prefix into success.
            while let Some(chunk) = response.chunk().await? {
                capture.add(&chunk, false);
                // A highly compressed body can keep the decoder immediately ready.
                // Yield so cancellation and the deadline remain observable while draining.
                tokio::task::yield_now().await;
            }
            capture.add(&[], true);
            Ok::<_, anyhow::Error>(
                json!({"http":status.as_u16(),"stdout":capture.text().strip_prefix('\u{feff}').unwrap_or(capture.text()),"stderr":"","code":if status.is_success(){0}else{1},"ms":started.elapsed().as_millis()}),
            )
        };
        tokio::pin!(request);
        let deadline = tokio::time::sleep(Duration::from_secs_f64(seconds));
        tokio::pin!(deadline);
        let mut tick = tokio::time::interval(Duration::from_millis(20));
        loop {
            tokio::select! {result=&mut request=>return Ok(result.unwrap_or_else(|error|json!({"code":null,"stdout":"","stderr":"","error":error.to_string(),"timedOut":false,"ms":started.elapsed().as_millis()}))),_=&mut deadline=>break,_=tick.tick()=>{if cancel.load(Ordering::Acquire){break;}}}
        }
        Ok(
            json!({"code":null,"stdout":"","stderr":"","error":"timed out","timedOut":true,"cancelled":cancel.load(Ordering::Acquire),"ms":started.elapsed().as_millis()}),
        )
    }
}
