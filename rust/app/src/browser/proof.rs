//! Separate short-lived owned renderer for the plan proof gate, never a user tab.
use super::*;
use crate::proof_io::{Control, ReadCallback};
#[cfg(test)]
mod tests;
use anyhow::ensure;

pub(super) struct Policy {
    control: Control,
    workspace: PathBuf,
    private: PathBuf,
    target: String,
    session: String,
    frame: String,
    failure: Option<String>,
    status: i64,
    errors: Vec<String>,
    pending: BTreeMap<u64, String>,
}
impl Policy {
    pub(super) fn new(control: Control) -> Self {
        Self {
            control,
            workspace: PathBuf::new(),
            private: PathBuf::new(),
            target: String::new(),
            session: String::new(),
            frame: String::new(),
            failure: None,
            status: -1,
            errors: vec![],
            pending: BTreeMap::new(),
        }
    }
    pub(super) fn check(&self) -> Result<()> {
        self.control.check()?;
        if let Some(error) = &self.failure {
            bail!("{error}")
        }
        Ok(())
    }
    fn error(&mut self, text: String) {
        if self.errors.len() < 8 {
            self.errors.push(crate::plan::prefix(&text, 300));
        }
    }
}
impl Inner {
    fn proof_send(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<()> {
        let id = self.next_id;
        self.next_id += 1;
        let mut message = json!({"id":id,"method":method,"params":params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.socket
            .send(Message::Text(message.to_string().into()))?;
        if let Some(policy) = &mut self.proof {
            policy.pending.insert(id, method.to_owned());
        }
        Ok(())
    }
    pub(super) fn proof_event(&mut self, event: &Value) {
        let Some(policy) = self.proof.as_mut() else {
            return;
        };
        if policy.target.is_empty() {
            return;
        }
        if let Some(id) = event["id"].as_u64()
            && let Some(method) = policy.pending.remove(&id)
            && let Some(error) = event.get("error")
        {
            policy.failure = Some(format!("Preview safety command {method} failed: {error}"));
            return;
        }
        let method = event["method"].as_str().unwrap_or("");
        let params = &event["params"];
        let mut actions = vec![];
        if method == "Target.attachedToTarget" && params["targetInfo"]["type"] == "page" {
            if params["targetInfo"]["targetId"] != policy.target {
                actions.push((
                    None,
                    "Target.closeTarget",
                    json!({"targetId":params["targetInfo"]["targetId"]}),
                ));
            } else {
                actions.push((
                    params["sessionId"].as_str().map(str::to_owned),
                    "Runtime.runIfWaitingForDebugger",
                    json!({}),
                ));
            }
        }
        if event["sessionId"] == policy.session {
            match method {
                "Fetch.requestPaused" => {
                    let main = params["frameId"] == policy.frame;
                    let allowed = !main
                        || crate::proof_io::allowed(
                            params["request"]["url"].as_str().unwrap_or(""),
                            &policy.workspace,
                            &policy.private,
                        )
                        .unwrap_or(false);
                    actions.push((
                        Some(policy.session.clone()),
                        if allowed {
                            "Fetch.continueRequest"
                        } else {
                            "Fetch.failRequest"
                        },
                        if allowed {
                            json!({"requestId":params["requestId"]})
                        } else {
                            json!({"requestId":params["requestId"],"errorReason":"BlockedByClient"})
                        },
                    ));
                }
                "Network.responseReceived"
                    if params["type"] == "Document" && params["frameId"] == policy.frame =>
                {
                    policy.status = params["response"]["status"].as_f64().unwrap_or(-1.) as i64
                }
                "Runtime.consoleAPICalled" if params["type"] == "error" => {
                    let text = params["args"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|v| {
                            v.get("value")
                                .map(crate::js_value::string)
                                .or_else(|| v["description"].as_str().map(str::to_owned))
                                .unwrap_or_default()
                        })
                        .collect::<Vec<_>>()
                        .join(" ");
                    let frame = params.pointer("/stackTrace/callFrames/0");
                    let source = frame.and_then(|v| v["url"].as_str()).unwrap_or("");
                    let suffix = if source.is_empty() {
                        String::new()
                    } else {
                        format!(
                            " ({}:{})",
                            source.rsplit(['/', '\\']).next().unwrap_or(source),
                            frame.and_then(|v| v["lineNumber"].as_u64()).unwrap_or(0) + 1
                        )
                    };
                    policy.error(format!("{text}{suffix}"));
                }
                "Runtime.exceptionThrown" => policy.error(
                    params["exceptionDetails"]["exception"]["description"]
                        .as_str()
                        .or(params["exceptionDetails"]["text"].as_str())
                        .unwrap_or("Page exception")
                        .into(),
                ),
                "Page.javascriptDialogOpening" => actions.push((
                    Some(policy.session.clone()),
                    "Page.handleJavaScriptDialog",
                    json!({"accept":false}),
                )),
                _ => {}
            }
        }
        for (session, method, params) in actions {
            if let Err(error) = self.proof_send(session.as_deref(), method, params) {
                if let Some(policy) = &mut self.proof {
                    policy.failure = Some(error.to_string());
                }
                break;
            }
        }
    }
    fn proof_pump(&mut self, duration: Duration) -> Result<()> {
        let end = Instant::now() + duration;
        while Instant::now() < end {
            if let Some(policy) = &self.proof {
                policy.check()?;
            }
            if let Some(event) = self.read_message()? {
                self.event(event);
            }
        }
        Ok(())
    }
}
struct Profile(PathBuf);
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A fresh private profile is required; existing managed/user profiles are never reused.
pub fn glimpse(
    options: BrowserOptions,
    workspace: &Path,
    private: &Path,
    args: Value,
    control: Control,
) -> Result<Value> {
    control.check()?;
    let address = args["url"].as_str().unwrap_or("");
    if !crate::proof_io::allowed(address, workspace, private)? {
        return Ok(json!({"ok":false,"error":"not a page of the project"}));
    }
    if options.profile_dir.exists() {
        bail!("Proof preview requires a fresh owned browser profile");
    }
    let profile = Profile(options.profile_dir.clone());
    let browser = Browser::launch_controlled(options, Some(control.clone()))?;
    let result = (|| -> Result<Value> {
        let tab = browser.create_tab("plan-proof", "about:blank")?;
        let mut inner = browser.lock()?;
        let session = inner.session(&tab.id)?;
        let target = inner.tabs[&tab.id].target.clone();
        let frame =
            inner.call(Some(&session), "Page.getFrameTree", json!({}))?["frameTree"]["frame"]["id"]
                .as_str()
                .context("Preview browser did not report its main frame")?
                .to_owned();
        let policy = inner
            .proof
            .as_mut()
            .context("Missing owned preview policy")?;
        policy.workspace = workspace.to_path_buf();
        policy.private = private.to_path_buf();
        policy.target = target;
        policy.session = session.clone();
        policy.frame = frame;
        inner.call(
            None,
            "Target.setAutoAttach",
            json!({"autoAttach":true,"waitForDebuggerOnStart":true,"flatten":true}),
        )?;
        inner.call(Some(&session), "Network.enable", json!({}))?;
        inner.call(Some(&session),"Fetch.enable",json!({"patterns":[{"urlPattern":"*","resourceType":"Document","requestStage":"Request"}]}))?;
        inner.navigate(&tab.id, address)?;
        inner.proof_pump(Duration::from_millis(900))?;
        let info = inner.info(&tab.id)?;
        let mut shots = vec![];
        let status = inner.proof.as_ref().unwrap().status;
        if status >= 500 {
            return Ok(
                json!({"ok":false,"status":status,"title":"","errors":inner.proof.as_ref().unwrap().errors,"shots":[],"error":format!("the server answered {status}")}),
            );
        }
        if args["shots"] == true {
            for (width, height, mobile) in [(390, 844, true), (1440, 900, false)] {
                for dark in [false, true] {
                    inner.call(Some(&session),"Emulation.setDeviceMetricsOverride",json!({"width":width,"height":height,"deviceScaleFactor":1,"mobile":mobile}))?;
                    inner.call(Some(&session),"Emulation.setEmulatedMedia",json!({"features":[{"name":"prefers-color-scheme","value":if dark{"dark"}else{"light"}}]}))?;
                    inner.proof_pump(Duration::from_millis(350))?;
                    let shot=inner.call(Some(&session),"Page.captureScreenshot",json!({"format":"jpeg","quality":72,"clip":{"x":0,"y":0,"width":width,"height":height,"scale":(720./width as f64).min(1.)}}))?;
                    let data = shot["data"]
                        .as_str()
                        .context("Preview browser returned no screenshot")?;
                    ensure!(
                        data.len() <= 12_000_000,
                        "Preview screenshot exceeds its bounded limit"
                    );
                    let bytes = base64::engine::general_purpose::STANDARD.decode(data)?;
                    ensure!(
                        crate::attachments::sniff_image(&bytes) == Some("image/jpeg"),
                        "Preview browser returned no JPEG picture"
                    );
                    let dimensions = image::ImageReader::new(std::io::Cursor::new(bytes))
                        .with_guessed_format()?
                        .into_dimensions()?;
                    let scale = (720. / width as f64).min(1.);
                    ensure!(
                        dimensions
                            == (
                                (width as f64 * scale) as u32,
                                (height as f64 * scale) as u32
                            ),
                        "Preview browser returned a picture of the wrong viewport"
                    );
                    shots.push(json!({"label":format!("{width} px wide, {}",if dark{"dark"}else{"light"}),"url":format!("data:image/jpeg;base64,{data}")}));
                }
            }
        }
        Ok(
            json!({"ok":true,"status":status,"title":info.title,"errors":inner.proof.as_ref().unwrap().errors,"shots":shots}),
        )
    })();
    // Drop stops/reaps this process without touching the app's working browser.
    if let Some(child) = browser.lock()?.child.take() {
        child.stop();
    }
    drop(browser);
    drop(profile);
    control.check()?;
    result.or_else(|error|Ok(json!({"ok":false,"status":-1,"title":"","errors":[],"shots":[],"error":format!("the page could not be looked at: {error}")})))
}
pub fn callback(
    profile_root: PathBuf,
    executable: Option<PathBuf>,
    workspace: PathBuf,
    private: PathBuf,
) -> ReadCallback {
    Arc::new(move |args, control| {
        let options = BrowserOptions {
            profile_dir: profile_root.join(format!("proof-{}", uuid::Uuid::new_v4())),
            executable: executable.clone(),
            width: 1440,
            height: 900,
            ..Default::default()
        };
        let workspace = workspace.clone();
        let private = private.clone();
        Box::pin(async move { glimpse(options, &workspace, &private, args, control) })
    })
}
