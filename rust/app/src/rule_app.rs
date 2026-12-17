//! One profile-owned Rules runtime shared by main/Quick windows and agent workers.
use anyhow::{Context, Result, ensure};
use gpui::Global;
use scoria::rules::{Notice, RulesRuntime};
use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Mutex, mpsc},
    task::{Context as TaskContext, Poll},
    thread::JoinHandle,
    time::Instant,
};

#[derive(Clone)]
pub struct RuleApp {
    pub runtime: RulesRuntime,
    pub home: PathBuf,
    notices: Arc<Mutex<mpsc::Receiver<Notice>>>,
}
impl Global for RuleApp {}
impl RuleApp {
    pub fn new(home: PathBuf, profile: PathBuf) -> Result<Self> {
        let (tx, rx) = mpsc::sync_channel(64);
        let notify = Arc::new(move |notice| {
            tx.try_send(notice)
                .map_err(|_| anyhow::anyhow!("Rules notification receiver has closed"))
        });
        Ok(Self {
            runtime: RulesRuntime::new(home.clone(), profile, Some(notify))?,
            home,
            notices: Arc::new(Mutex::new(rx)),
        })
    }
    pub fn notices(&self) -> Vec<Notice> {
        self.notices
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .try_iter()
            .take(64)
            .collect()
    }
}
/// An explicit profile must never import or execute the real user's hooks.
pub fn home(profile: &Path, explicit_profile: bool, user_home: Option<PathBuf>) -> Result<PathBuf> {
    ensure!(profile.is_absolute(), "Rules profile must be absolute");
    let home = if explicit_profile {
        profile.join("home")
    } else {
        user_home.context("Cannot locate the user's Rules home")?
    };
    ensure!(home.is_absolute(), "Rules home must be absolute");
    Ok(home)
}

struct Completion {
    receiver: tokio::sync::oneshot::Receiver<Result<serde_json::Value>>,
    worker: Option<JoinHandle<()>>,
    cancel: Arc<AtomicBool>,
}
pub fn activity(
    event: &str,
    got: &serde_json::Value,
    mut render: impl FnMut(&str, serde_json::Value) -> String,
) -> Vec<String> {
    use scoria::{localization::js_truthy, rules::editor as ed};
    use serde_json::{Value, json};
    let mut lines = vec![];
    for item in got["acted"].as_array().into_iter().flatten() {
        let name = item
            .get("name")
            .filter(|value| js_truthy(value))
            .cloned()
            .unwrap_or(json!(""));
        let decision = item["decision"].as_str().unwrap_or_default();
        let key = if decision == "deny" && matches!(event, "PreToolUse" | "PermissionRequest") {
            Some("blocked")
        } else if decision == "allow" && event == "PermissionRequest" {
            Some("answered")
        } else if decision == "allow" && event == "PreToolUse" {
            Some("allowed")
        } else if js_truthy(&item["block"]) && matches!(event, "TaskCreated" | "TaskCompleted") {
            Some("plan")
        } else if js_truthy(&item["block"]) && event == "PreCompact" {
            Some("compact")
        } else {
            None
        };
        if let Some(key) = key {
            lines.push(render(&format!("rule.line.{key}"), json!({"name":name})));
        } else if js_truthy(&item["block"]) && matches!(event, "Stop" | "SubagentStop") {
            let reason = got
                .get("blockReason")
                .filter(|v| js_truthy(v))
                .map(ed::display)
                .unwrap_or_default();
            let why = if let Some((command, _)) = reason
                .strip_prefix("The check `")
                .and_then(|s| s.split_once('`'))
            {
                let command =
                    String::from_utf16_lossy(&command.encode_utf16().take(60).collect::<Vec<_>>());
                render("rule.line.check", json!({"command":command}))
            } else {
                let first = reason
                    .split('\n')
                    .map(ed::trim)
                    .find(|s| !s.is_empty())
                    .unwrap_or_default();
                String::from_utf16_lossy(&first.encode_utf16().take(140).collect::<Vec<_>>())
            };
            lines.push(render("rule.line.kept", json!({"name":name,"why":why})));
        }
    }
    let acted = got["acted"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let name = |item: Option<&Value>| {
        item.and_then(|item| item.get("name"))
            .filter(|v| js_truthy(v))
            .cloned()
            .unwrap_or(json!(""))
    };
    if js_truthy(&got["input"]) && matches!(event, "PreToolUse" | "PermissionRequest") {
        lines.push(render(
            "rule.line.changed",
            json!({"name":name(acted.first())}),
        ));
    }
    if got["context"]
        .as_array()
        .is_some_and(|items| !items.is_empty())
        && matches!(
            event,
            "PostToolUse" | "PostToolUseFailure" | "PostToolBatch" | "PreToolUse"
        )
    {
        let owner = acted
            .iter()
            .find(|item| !js_truthy(&item["decision"]) && !js_truthy(&item["block"]))
            .or_else(|| acted.first());
        lines.push(render("rule.line.told", json!({"name":name(owner)})));
    }
    lines
}
impl Drop for Completion {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.cancel.store(true, Ordering::Release);
            let _ = worker.join();
        }
    }
}
impl Future for Completion {
    type Output = Result<serde_json::Value>;
    fn poll(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
        match Pin::new(&mut self.receiver).poll(cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(result) => {
                if let Some(worker) = self.worker.take()
                    && worker.join().is_err()
                {
                    return Poll::Ready(Err(anyhow::anyhow!("Rules completion worker failed")));
                }
                Poll::Ready(
                    result
                        .map_err(|_| {
                            anyhow::anyhow!("Rules completion worker ended without a result")
                        })
                        .and_then(|value| value),
                )
            }
        }
    }
}
/// The future owns its provider worker. Drop signals cancellation and joins it;
/// callers must poll/drop this future on an off-UI executor.
pub fn complete(
    config: scoria::providers::ProviderConfig,
    mut options: scoria::providers::CompletionOptions,
    messages: Vec<serde_json::Value>,
    cancel: Arc<AtomicBool>,
    deadline: Instant,
    auth: Option<Arc<scoria::chatgpt::ChatGptAuth>>,
) -> scoria::rules::EffectFuture {
    if cancel.load(Ordering::Acquire) || Instant::now() >= deadline {
        return Box::pin(async { Err(anyhow::anyhow!("Rules completion cancelled or timed out")) });
    }
    owned(cancel, move |worker_cancel| {
        anyhow::ensure!(
            !worker_cancel.load(Ordering::Acquire) && Instant::now() < deadline,
            "Rules completion cancelled or timed out"
        );
        if config.id == "chatgpt" && options.account.is_none() {
            options.account = Some(
                auth.context("ChatGPT sign-in is unavailable")?
                    .credentials(&worker_cancel)?
                    .responses_credentials(),
            );
        }
        let result = scoria::providers::complete_with_options(
            &config,
            &messages,
            "",
            &options,
            |_| {},
            &worker_cancel,
        )?;
        anyhow::ensure!(
            !worker_cancel.load(Ordering::Acquire),
            "Rules completion cancelled"
        );
        Ok(result
            .get("content")
            .cloned()
            .unwrap_or(serde_json::json!("")))
    })
}
/// Own one blocking application operation. Drop signals cancellation and joins
/// its worker. Retain this future in RulesRuntime::work; poll/drop off the UI.
pub fn owned(
    cancel: Arc<AtomicBool>,
    work: impl FnOnce(Arc<AtomicBool>) -> Result<serde_json::Value> + Send + 'static,
) -> scoria::rules::EffectFuture {
    if cancel.load(Ordering::Acquire) {
        return Box::pin(async { Err(anyhow::anyhow!("Rules work cancelled")) });
    }
    let (tx, receiver) = tokio::sync::oneshot::channel();
    let worker_cancel = cancel.clone();
    match std::thread::Builder::new()
        .name("scoria-rule-work".into())
        .spawn(move || {
            let result = (|| -> Result<serde_json::Value> {
                anyhow::ensure!(
                    !worker_cancel.load(Ordering::Acquire),
                    "Rules work cancelled"
                );
                work(worker_cancel)
            })();
            let _ = tx.send(result);
        }) {
        Ok(worker) => Box::pin(Completion {
            receiver,
            worker: Some(worker),
            cancel,
        }),
        Err(error) => Box::pin(async move { Err(error.into()) }),
    }
}
/// Resolve OAuth only if a rule actually asks the model, not for a blocked turn.
pub fn prompt_with_auth(
    config: scoria::providers::ProviderConfig,
    mut options: scoria::providers::CompletionOptions,
    auth: Option<Arc<scoria::chatgpt::ChatGptAuth>>,
) -> scoria::rules::Prompt {
    options.tools.clear();
    options.copilot_session = None;
    options.copilot_side_job = true;
    options.antigravity_context = None;
    options.antigravity_progress = None;
    options.max_tokens = Some(400);
    options.output_limit = None;
    Arc::new(move |request| {
        complete(
            config.clone(),
            options.clone(),
            request.messages,
            request.cancel,
            request.deadline,
            auth.clone(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hook_prompt_uses_a_bounded_tool_free_owned_provider_request() {
        use serde_json::{Value, json};
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let config = scoria::providers::ProviderConfig {
            id: "custom".into(),
            model: "owned-fixture".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        };
        listener.set_nonblocking(true).unwrap();
        let peer = std::thread::spawn(move || {
            let until = Instant::now() + std::time::Duration::from_secs(8);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < until, "Owned request absent");
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut bytes = vec![];
            let mut buf = [0; 4096];
            let body: Value = loop {
                let count = socket.read(&mut buf).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buf[..count]);
                if let Some(at) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                    let size = String::from_utf8_lossy(&bytes[..at])
                        .lines()
                        .find_map(|line| {
                            line.split_once(':')
                                .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                                .map(|(_, size)| size.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    if bytes.len() >= at + 4 + size {
                        break serde_json::from_slice(&bytes[at + 4..at + 4 + size]).unwrap();
                    }
                }
            };
            let reply = json!({"choices":[{"message":{"role":"assistant","content":"owned answer"},"finish_reason":"stop"}]}).to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
            body
        });
        let options = scoria::providers::CompletionOptions {
            tools: vec![json!({"type":"function","function":{"name":"must_not_be_advertised"}})],
            max_tokens: Some(9000),
            output_limit: Some(9000),
            ..Default::default()
        };
        let callback = prompt_with_auth(config, options, None);
        let cancel = Arc::new(AtomicBool::new(false));
        let request = scoria::rules::PromptRequest {
            messages: vec![json!({"role":"user","content":"owned question"})],
            action: json!({"type":"prompt"}),
            chat: "owned-chat".into(),
            cancel,
            deadline: Instant::now() + std::time::Duration::from_secs(10),
        };
        let answer = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(callback(request))
            .unwrap();
        assert_eq!(answer, "owned answer");
        let body = peer.join().unwrap();
        assert_eq!(body["max_tokens"], 400);
        assert!(
            body.get("tools")
                .is_none_or(|value| value.as_array().is_some_and(Vec::is_empty))
        );
    }
    #[test]
    fn dropping_a_pending_hook_completion_cancels_and_reaps_its_socket_worker() {
        use std::io::Read;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let config = scoria::providers::ProviderConfig {
            id: "custom".into(),
            model: "owned-fixture".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let (ready, accepted) = mpsc::channel();
        let peer = std::thread::spawn(move || {
            let until = Instant::now() + std::time::Duration::from_secs(8);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < until, "Owned request absent");
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            ready.send(()).unwrap();
            let mut bytes = [0; 4096];
            loop {
                match socket.read(&mut bytes) {
                    Ok(0) => break,
                    Ok(_) => {}
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::ConnectionReset
                                | std::io::ErrorKind::ConnectionAborted
                        ) =>
                    {
                        break;
                    }
                    Err(error) => panic!("Owned completion socket was not closed: {error}"),
                }
            }
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let future = complete(
            config,
            Default::default(),
            vec![serde_json::json!({"role":"user","content":"owned pending"})],
            cancel.clone(),
            Instant::now() + std::time::Duration::from_secs(10),
            None,
        );
        accepted
            .recv_timeout(std::time::Duration::from_secs(8))
            .unwrap();
        drop(future);
        assert!(cancel.load(Ordering::Acquire));
        peer.join().unwrap();
    }
    #[test]
    fn explicit_profiles_never_fall_back_to_the_host_hook_home() {
        let root = std::env::temp_dir().join("scoria-rule-root-policy");
        let host = root.join("host");
        let profile = root.join("owned-profile");
        assert_eq!(
            home(&profile, true, Some(host.clone())).unwrap(),
            profile.join("home")
        );
        assert_eq!(home(&profile, true, None).unwrap(), profile.join("home"));
        assert_eq!(home(&profile, false, Some(host.clone())).unwrap(), host);
        assert!(home(&profile, false, None).is_err());
        assert!(home(Path::new("relative"), true, None).is_err());
    }
    #[test]
    fn actual_source_rule_activity_text_and_turn_dedup_match() {
        use serde_json::{Value, json};
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let mut cases = vec![];
        for event in scoria::rules::schema()["events"]
            .as_object()
            .unwrap()
            .keys()
        {
            for name in [json!("Owned rule"), json!(0), json!(2.0), json!(["a", "b"])] {
                for decision in [Value::Null, json!("deny"), json!("allow"), json!("ask")] {
                    for reason in [
                        "\n  fix it\nsecond",
                        "The check `owned test` of a rule failed",
                        "The check `unterminated",
                    ] {
                        cases.push(json!({"event":event,"outcome":{"acted":[{"id":"r1","name":name,"decision":decision,"block":true,"stop":false},{"id":"r2","name":"context owner","decision":null,"block":false,"stop":false}],"blockReason":reason,"input":{},"context":["note"]}}));
                    }
                }
            }
        }
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut child = Command::new("node")
            .arg(root.join("rust/app/tests/support/rules-activity.cjs"))
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let expected: Vec<Vec<String>> = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(expected.len(), cases.len());
        for (case, expected) in cases.iter().zip(expected) {
            let lines = activity(
                case["event"].as_str().unwrap(),
                &case["outcome"],
                |key, params| scoria::rules::editor::serialize(&json!({"key":key,"params":params})),
            );
            let mut unique = vec![];
            for line in lines {
                if !unique.contains(&line) {
                    unique.push(line)
                }
            }
            assert_eq!(unique, expected, "{case}");
        }
        assert_eq!(cases.len(), 816);
    }
}
