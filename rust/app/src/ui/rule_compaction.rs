//! Source compaction hooks. Model work is retained; PostCompact follows acceptance/persistence.
use super::*;
use anyhow::{Result, ensure};
use scoria::rules::{EventContext, HookContext};

#[derive(Clone)]
pub(super) struct CompactionRules {
    context: scoria::agent::RuleContext,
    cwd: String,
    mode: scoria::permissions::ModeHandle,
    model: String,
}
pub(super) struct Compacted {
    snapshot: Vec<Value>,
    at: usize,
    marker: Option<Value>,
    pub blocked: bool,
    pub activity: Option<Value>,
    post: Option<(CompactionRules, &'static str)>,
    cancel: Arc<AtomicBool>,
}
impl CompactionRules {
    pub(super) fn with_model(mut self, model: String) -> Self {
        self.model = model;
        self
    }
    fn event_context(&self) -> EventContext<'_> {
        EventContext {
            hook: HookContext {
                chat: &self.context.chat,
                cwd: &self.cwd,
                mode: self.mode.get(),
                effort: self.context.effort.as_ref(),
                agent: None,
            },
            lang: &self.context.lang,
            cancel: self.context.turn_cancel.clone(),
            eligible: self.context.eligible,
            prompt: self.context.prompt.clone(),
        }
    }
    /// Off-UI caller only. No model credentials are resolved before PreCompact.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn summarize(
        &self,
        mut config: providers::ProviderConfig,
        messages: Vec<Value>,
        window: u64,
        output: u64,
        ghost: u8,
        mut options: providers::CompletionOptions,
        auth: Option<Arc<scoria::chatgpt::ChatGptAuth>>,
        trigger: &'static str,
    ) -> Result<Compacted> {
        ensure!(
            !self.context.turn_cancel.load(Ordering::Acquire),
            "Compaction cancelled"
        );
        let at = insertion(&messages);
        let mut prepared = Compacted {
            snapshot: messages,
            at,
            marker: None,
            blocked: false,
            activity: None,
            post: None,
            cancel: self.context.turn_cancel.clone(),
        };
        if at == 0 {
            return Ok(prepared);
        }
        ensure!(
            !config.model.trim().is_empty(),
            "Choose a model before compacting"
        );
        if config.id == "chatgpt" {
            config.base_url = "https://chatgpt.com/backend-api/codex".into();
        }
        if !matches!(config.id.as_str(), "chatgpt" | "copilot" | "antigravity") {
            providers::validate_api_config(&config)?;
        }
        let mut rules = self.clone();
        rules.context.effort = options.effort.clone().map(Value::String);
        rules.context.prompt = Some(crate::rule_app::prompt_with_auth(
            config.clone(),
            options.clone(),
            auth.clone(),
        ));
        let facts =
            json!({"extra":{"trigger":trigger,"custom_instructions":null},"trigger":trigger});
        let got =
            rules
                .context
                .runtime
                .fire_blocking("PreCompact", &facts, rules.event_context())?;
        let instructions = got.as_ref().map(|got| {
            if got.outcome.instructions.is_empty() {
                got.outcome.context.join(" ")
            } else {
                got.outcome.instructions.clone()
            }
        });
        prepared.blocked = got.as_ref().is_some_and(|got| got.outcome.block);
        prepared.activity = got.as_ref().map(serde_json::to_value).transpose()?;
        if prepared.blocked {
            return Ok(prepared);
        }
        let prefix = prepared.snapshot[..at].to_vec();
        let marker = rules.context.runtime.work_blocking(
            rules.context.turn_cancel.clone(),
            move |cancel| {
                crate::rule_app::owned(cancel, move |cancel| {
                    if config.id == "chatgpt" {
                        config.base_url = "https://chatgpt.com/backend-api/codex".into();
                        if options.account.is_none() {
                            options.account = Some(
                                auth.as_ref()
                                    .ok_or_else(|| {
                                        anyhow::anyhow!("ChatGPT sign-in is unavailable")
                                    })?
                                    .credentials(&cancel)?
                                    .responses_credentials(),
                            );
                        }
                    } else if config.api_key.is_empty()
                        && scoria::message_edit::requires_api_key(&config.id, &config.kind)
                    {
                        config.api_key = providers::credential_get(&config.id)?.unwrap_or_default();
                    }
                    scoria::message_edit::ensure_api_key(
                        &config.id,
                        &config.kind,
                        &config.api_key,
                    )?;
                    scoria::compaction::summarize_with_instructions(
                        &config,
                        &prefix,
                        window,
                        output,
                        ghost,
                        &options,
                        &cancel,
                        instructions.as_deref(),
                    )
                })
            },
        )?;
        let mut marker = marker;
        if !rules.model.is_empty() {
            marker["model"] = json!(rules.model);
        }
        prepared.marker = Some(marker);
        prepared.post = Some((rules, trigger));
        Ok(prepared)
    }
}
impl Compacted {
    pub(super) fn originals(&self) -> &[Value] {
        &self.snapshot
    }
    /// A changed conversation or cancellation never writes or starts PostCompact.
    /// The callback must durably save these originals before returning success.
    pub(super) fn commit(
        self,
        current: &[Value],
        persist: impl FnOnce(Vec<Value>) -> Result<()>,
    ) -> Result<bool> {
        ensure!(!self.cancel.load(Ordering::Acquire), "Compaction cancelled");
        let live_placeholder = current.len() == self.snapshot.len() + 1
            && current[..self.snapshot.len()] == self.snapshot
            && current.last() == Some(&json!({"role":"assistant","text":"","content":""}));
        ensure!(
            current == self.snapshot || live_placeholder,
            "Conversation changed while compacting; the summary was discarded"
        );
        if let Some((rules, _)) = &self.post {
            ensure!(
                !rules.context.turn_cancel.load(Ordering::Acquire),
                "Compaction cancelled"
            );
        }
        if self.blocked {
            return Ok(false);
        }
        let mut messages = self.snapshot;
        let mut summary = None;
        if let Some(mut marker) = self.marker {
            marker["resume"] = json!(self.at == messages.len());
            summary = Some(prefix(
                marker["summary"].as_str().unwrap_or_default(),
                20000,
            ));
            messages.insert(self.at, marker);
        }
        persist(messages)?;
        if let (Some((rules, trigger)), Some(summary)) = (self.post, summary)
            && !rules.context.turn_cancel.load(Ordering::Acquire)
        {
            let _ = rules.context.runtime.start_event(
                "PostCompact",
                &json!({"extra":{"trigger":trigger,"compact_summary":summary},"trigger":trigger}),
                rules.event_context(),
            );
        }
        Ok(true)
    }
}
fn prefix(text: &str, limit: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= limit
        })
        .collect()
}
pub(super) fn insertion(messages: &[Value]) -> usize {
    let mut at = messages.len();
    while at > 0 {
        let entry = &messages[at - 1];
        let empty_steps = entry
            .get("steps")
            .filter(|steps| scoria::localization::js_truthy(steps))
            .is_some_and(|steps| match steps {
                Value::Array(values) => values.is_empty(),
                Value::String(text) => text.is_empty(),
                _ => !steps
                    .get("length")
                    .is_some_and(scoria::localization::js_truthy),
            });
        if entry["role"] != "user" && !empty_steps {
            break;
        }
        at -= 1;
    }
    at
}
impl Scoria {
    pub(super) fn compaction_rules(
        &self,
        cancel: Arc<AtomicBool>,
        cx: &App,
    ) -> Result<CompactionRules> {
        ensure!(
            !self.read_only
                && !self.protection_changing.load(Ordering::Acquire)
                && !self.quick.deleting,
            "This chat cannot be compacted while ownership or protection is changing"
        );
        let chat = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
            .ok_or_else(|| anyhow::anyhow!("Open a saved chat before compacting"))?;
        ensure!(
            !chat.extra.contains_key("lock") || self.unlocked.contains_key(&chat.id),
            "Unlock this chat before compacting"
        );
        ensure!(
            self.routine_worker || !self.routines.chat_busy(&chat.id),
            "Wait for the routine to finish before compacting this chat"
        );
        let app = cx
            .try_global::<crate::rule_app::RuleApp>()
            .ok_or_else(|| anyhow::anyhow!("Rules runtime is unavailable"))?;
        let mut context = scoria::agent::RuleContext::new(
            app.runtime.clone(),
            chat.id.clone(),
            self.prefs.language.clone(),
            cancel,
        );
        context.eligible = !self.plain_chat();
        let cwd = if let Some(space) = &chat.space {
            PathBuf::from(&chat.folder).join(space)
        } else {
            PathBuf::from(&chat.folder)
        };
        Ok(CompactionRules {
            context,
            cwd: cwd.to_string_lossy().into_owned(),
            mode: self.permission_mode.clone(),
            model: self
                .resolved_model()
                .and_then(|model| model["id"].as_str().map(str::to_owned))
                .unwrap_or_else(|| self.pane_model.clone()),
        })
    }
    pub(super) fn compaction_owner(
        &self,
        active: &Option<String>,
        owner: &Arc<AtomicBool>,
    ) -> bool {
        self.active == *active
            && Arc::ptr_eq(&self.cancel, owner)
            && !owner.load(Ordering::Acquire)
            && !self.read_only
            && !self.protection_changing.load(Ordering::Acquire)
            && !self.quick.deleting
            && self.active.as_ref().is_some_and(|id| {
                (self.routine_worker || !self.routines.chat_busy(id))
                    && self.library.chats.iter().any(|chat| {
                        &chat.id == id
                            && (!chat.extra.contains_key("lock") || self.unlocked.contains_key(id))
                    })
            })
    }
    pub(super) fn start_model_rules(&mut self, from: &str, to: &Value, cx: &mut Context<Self>) {
        let target = to["id"].as_str().unwrap_or_default();
        if from == target {
            return;
        }
        let Some(chat) = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
            .cloned()
        else {
            return;
        };
        let cancel = Arc::new(AtomicBool::new(false)); // Source ruleModel has no turn controller.
        let Ok(mut rules) = self.compaction_rules(cancel, cx) else {
            return;
        };
        if !rules.context.eligible {
            return;
        }
        rules.context.model = Some(target.into());
        rules.context.effort = Some(json!(self.pane_effort));
        if let Some(mut config) = self.shared_providers.lock().ok().and_then(|configs| {
            configs
                .get(to["provider"].as_str().unwrap_or_default())
                .cloned()
        }) {
            config.model = to["api"].as_str().unwrap_or(target).into();
            if config.id == "chatgpt" {
                config.base_url = "https://chatgpt.com/backend-api/codex".into();
            }
            let options = providers::CompletionOptions {
                session: chat.id.clone(),
                effort: Some(self.pane_effort.clone()),
                route: to.get("route").cloned(),
                vision: to["vision"].as_bool(),
                thinking: to["thinking"].as_str().map(str::to_owned),
                usage: Some(scoria::usage::Usage(self.store.clone())),
                usage_name: to["name"].as_str().map(str::to_owned),
                ..Default::default()
            };
            rules.context.prompt = Some(crate::rule_app::prompt_with_auth(
                config,
                options,
                self.auth.service.clone(),
            ));
        }
        let facts = model_switch_facts(from, target);
        let (tx, rx) = mpsc::channel();
        if rules
            .context
            .runtime
            .start_event_with(
                "PostModelSwitch",
                &facts,
                rules.event_context(),
                move |result| {
                    let _ = tx.send(result);
                },
            )
            .is_err()
        {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(20))
                    .await;
                match rx.try_recv() {
                    Ok(result) => {
                        let _ = this.update(cx, |this, _| {
                            if this.read_only || this.protection_changing.load(Ordering::Acquire) {
                                return;
                            }
                            let current = this
                                .library
                                .chats
                                .iter()
                                .find(|current| current.id == chat.id);
                            if !current.is_some_and(|current| {
                                current.folder == chat.folder
                                    && current.space == chat.space
                                    && current.extra.get("kind") == chat.extra.get("kind")
                                    && (!current.extra.contains_key("lock")
                                        || this.unlocked.contains_key(&chat.id))
                            }) {
                                return;
                            }
                            if let Ok(Some(got)) = result
                                && let Some(note) = scoria::agent::started_rule_note(&got)
                            {
                                let queue = this.pending_rule_notes.entry(chat.id).or_default();
                                if let Ok(mut notes) = queue.lock() {
                                    notes.push(note);
                                }
                            }
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => break,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
        })
        .detach();
    }
    pub(super) fn compaction_activity(&mut self, got: Option<&Value>) {
        let Some(got) = got else { return };
        let lines = crate::rule_app::activity("PreCompact", got, |key, params| {
            let mut text = self.t(key);
            for (key, value) in params.as_object().into_iter().flatten() {
                text = text.replace(
                    &format!("{{{key}}}"),
                    &scoria::rules::editor::display(value),
                );
            }
            text
        });
        if !lines.is_empty() {
            self.status = lines.join("\n");
        }
        if let (Some(chat), Some(at)) = (
            self.active.clone(),
            self.conversation
                .messages
                .iter()
                .rposition(|message| message["role"] == "assistant"),
        ) {
            let notes = self.rule_notes.entry((chat, at)).or_default();
            for line in lines {
                if !notes.contains(&line) {
                    notes.push(line)
                }
            }
        }
    }
}
fn model_switch_facts(from: &str, to: &str) -> Value {
    fn name(id: &str) -> &str {
        if let Some((prefix, rest)) = id.split_once(':')
            && !prefix.is_empty()
            && prefix.bytes().all(|b| b.is_ascii_lowercase())
        {
            rest
        } else {
            id
        }
    }
    let from = name(from);
    let to = name(to);
    json!({"to_model":to,"extra":{"from_model":from,"to_model":to,"requested_model":to,"source":"picker"}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        io::{Read, Write},
        net::TcpListener,
        thread,
        time::Instant,
    };
    struct Fixture {
        root: PathBuf,
        rules: CompactionRules,
        saved: Arc<AtomicBool>,
        post: Arc<AtomicBool>,
    }
    impl Fixture {
        fn new(actions: Vec<Value>) -> Self {
            let root = std::env::temp_dir()
                .join(format!("scoria-ui-rule-compact-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(root.join("project")).unwrap();
            let saved = Arc::new(AtomicBool::new(false));
            let committed = saved.clone();
            let post = Arc::new(AtomicBool::new(false));
            let seen = post.clone();
            let runtime = scoria::rules::RulesRuntime::new(
                root.join("home"),
                root.join("private"),
                Some(Arc::new(move |_| {
                    anyhow::ensure!(
                        committed.load(Ordering::Acquire),
                        "PostCompact ran before persistence"
                    );
                    seen.store(true, Ordering::Release);
                    Ok(())
                })),
            )
            .unwrap();
            runtime.service().write_user(&[json!({"id":"pre","name":"Pre","event":"PreCompact","then":actions}),json!({"id":"post","name":"Post","event":"PostCompact","then":[{"type":"notify","text":"Saved"}]})]).unwrap();
            let mut context = scoria::agent::RuleContext::new(
                runtime,
                "owned-chat",
                "en",
                Arc::new(AtomicBool::new(false)),
            );
            context.eligible = true;
            let rules = CompactionRules {
                context,
                cwd: root.join("project").to_string_lossy().into_owned(),
                mode: Default::default(),
                model: "custom:canonical-model".into(),
            };
            Self {
                root,
                rules,
                saved,
                post,
            }
        }
        fn save(&self, messages: Vec<Value>) -> Result<()> {
            Store::new(self.root.join("store")).write("accepted", &json!(messages))?;
            self.saved.store(true, Ordering::Release);
            Ok(())
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            self.rules.context.runtime.shutdown_blocking().unwrap();
            let _ = fs::remove_dir_all(&self.root);
        }
    }
    fn messages() -> Vec<Value> {
        vec![
            json!({"role":"user","text":"Question","content":"Question","attachments":[{"unknown":"kept"}]}),
            json!({"role":"assistant","text":"Answer","content":"Answer","steps":[{"role":"assistant","content":"Answer"}]}),
        ]
    }
    fn source(cases: Value) -> Value {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut child = std::process::Command::new("node")
            .arg(root.join("rust/app/tests/support/rules-compaction.cjs"))
            .arg(root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(cases.to_string().as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn request(socket: &mut std::net::TcpStream) -> Value {
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = vec![];
        let mut buffer = [0; 4096];
        loop {
            let n = socket.read(&mut buffer).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&buffer[..n]);
            if let Some(at) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                let length = String::from_utf8_lossy(&bytes[..at])
                    .lines()
                    .find_map(|line| {
                        line.split_once(':')
                            .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                            .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap();
                if bytes.len() >= at + 4 + length {
                    return serde_json::from_slice(&bytes[at + 4..at + 4 + length]).unwrap();
                }
            }
        }
    }
    fn peer(bodies: Vec<String>) -> (providers::ProviderConfig, thread::JoinHandle<Vec<Value>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let config = providers::ProviderConfig {
            id: "custom".into(),
            model: "transport-alias".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let worker = thread::spawn(move || {
            let mut requests = vec![];
            for body in bodies {
                let until = Instant::now() + Duration::from_secs(6);
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < until, "Owned request missing");
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(error) => panic!("{error}"),
                    }
                };
                requests.push(request(&mut socket));
                write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            }
            requests
        });
        (config, worker)
    }
    fn answer() -> String {
        json!({"choices":[{"message":{"role":"assistant","content":"Owned summary"},"finish_reason":"stop"}]}).to_string()
    }
    #[core::prelude::v1::test]
    fn source_manual_switch_auto_triggers_insertion_resume_and_save_before_post_match() {
        for (manual, switch, pending) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let fixture = Fixture::new(vec![
                json!({"type":"context","text":"Keep alpha"}),
                json!({"type":"context","text":"Keep beta"}),
            ]);
            let mut originals = messages();
            if pending {
                originals.push(json!({"role":"user","text":"Pending","content":"Pending"}));
            }
            let (config, model) = peer(vec![answer()]);
            let trigger = if manual || switch { "manual" } else { "auto" };
            let prepared = fixture
                .rules
                .summarize(
                    config,
                    originals.clone(),
                    128000,
                    8000,
                    0,
                    Default::default(),
                    None,
                    trigger,
                )
                .unwrap();
            let got = prepared.activity.clone();
            let expected =
                source(json!([{"messages":originals,"manual":manual,"switch":switch,"got":got}]));
            let requests = model.join().unwrap();
            let source_request = expected[0]["events"]
                .as_array()
                .unwrap()
                .iter()
                .find(|event| event["kind"] == "model")
                .unwrap();
            assert_eq!(
                requests[0]["messages"][0]["content"],
                source_request["messages"][0]["content"]
            );
            assert!(!fixture.post.load(Ordering::Acquire));
            assert!(
                prepared
                    .commit(&originals, |messages| fixture.save(messages))
                    .unwrap()
            );
            let saved = Store::new(fixture.root.join("store"))
                .read("accepted")
                .unwrap()
                .unwrap();
            let marker = saved
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["role"] == "compact")
                .unwrap();
            let source_marker = expected[0]["messages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["role"] == "compact")
                .unwrap();
            for key in ["role", "summary", "resume", "model", "count"] {
                assert_eq!(marker[key], source_marker[key], "{key}");
            }
            assert_eq!(saved[0], originals[0]);
            let until = Instant::now() + Duration::from_secs(3);
            while !fixture.post.load(Ordering::Acquire) && Instant::now() < until {
                thread::sleep(Duration::from_millis(2));
            }
            assert!(fixture.post.load(Ordering::Acquire));
            assert!(fixture.rules.context.runtime.diagnostics().is_empty());
            let events = expected[0]["events"].as_array().unwrap();
            assert_eq!(
                events
                    .iter()
                    .map(|event| event["kind"].as_str().unwrap())
                    .collect::<Vec<_>>(),
                ["rule", "model", "save", "rule"]
            );
            assert_eq!(events[0]["facts"]["trigger"], trigger);
            assert_eq!(events[3]["event"], "PostCompact");
        }
    }
    #[core::prelude::v1::test]
    fn blocked_summary_does_not_resolve_oauth_request_model_or_save() {
        let fixture = Fixture::new(vec![json!({"type":"deny","reason":"Keep the history"})]);
        let originals = messages();
        let config = providers::ProviderConfig {
            id: "chatgpt".into(),
            model: "unused-alias".into(),
            ..Default::default()
        };
        let prepared = fixture
            .rules
            .summarize(
                config,
                originals.clone(),
                128000,
                8000,
                0,
                Default::default(),
                None,
                "manual",
            )
            .unwrap();
        assert!(prepared.blocked);
        let expected =
            source(json!([{"messages":originals,"manual":true,"got":prepared.activity}]));
        assert_eq!(expected[0]["ok"], false);
        assert_eq!(expected[0]["events"].as_array().unwrap().len(), 1);
        assert!(
            !prepared
                .commit(&originals, |_| panic!("Blocked summary must not save"))
                .unwrap()
        );
        assert!(!fixture.post.load(Ordering::Acquire));
        assert_eq!(fixture.rules.context.runtime.task_count(), 0);
    }
    #[core::prelude::v1::test]
    fn failed_persist_changed_snapshot_or_cancel_never_starts_postcompact() {
        for mode in ["save", "changed", "cancel"] {
            let fixture = Fixture::new(vec![json!({"type":"context","text":"Keep"})]);
            let originals = messages();
            let (config, model) = peer(vec![answer()]);
            let prepared = fixture
                .rules
                .summarize(
                    config,
                    originals.clone(),
                    128000,
                    8000,
                    0,
                    Default::default(),
                    None,
                    "manual",
                )
                .unwrap();
            model.join().unwrap();
            let mut current = originals.clone();
            if mode == "changed" {
                current.push(json!({"role":"user","content":"Newer work"}));
            }
            if mode == "cancel" {
                fixture
                    .rules
                    .context
                    .turn_cancel
                    .store(true, Ordering::Release);
            }
            let result = prepared.commit(&current, |_| {
                assert_eq!(mode, "save");
                anyhow::bail!("Owned disk failure")
            });
            assert!(result.is_err());
            assert!(!fixture.post.load(Ordering::Acquire));
            assert_eq!(
                current,
                if mode == "changed" {
                    let mut expected = originals;
                    expected.push(json!({"role":"user","content":"Newer work"}));
                    expected
                } else {
                    originals
                }
            );
        }
    }
    #[core::prelude::v1::test]
    fn source_postmodelswitch_prefix_and_started_context_match() {
        for (from, to) in [
            ("custom:old", "custom:new"),
            ("OPENAI:old", "Other:new"),
            ("a1:old", "b2:new"),
            (":old", ":new"),
            ("plain", "new"),
            ("custom:old:part", "custom:new:part"),
        ] {
            let got =
                json!({"context":["Keep the requested model"],"acted":[{"name":"Owned rule"}]});
            let expected = source(json!([{"op":"model","from":from,"to":to,"got":got}]));
            let actual = model_switch_facts(from, to);
            assert_eq!(actual, expected[0]["events"][0]["facts"]);
            let fired = scoria::rules::Fired {
                outcome: scoria::rules::Outcome {
                    context: vec!["Keep the requested model".into()],
                    ..Default::default()
                },
                rules: vec![],
                acted: vec![json!({"name":"Owned rule"})],
            };
            assert_eq!(
                scoria::agent::started_rule_note(&fired).unwrap(),
                expected[0]["notes"][0]
            );
        }
    }
    #[core::prelude::v1::test]
    fn shutdown_cancels_and_joins_an_owned_summary_socket_worker() {
        let fixture = Fixture::new(vec![json!({"type":"context","text":"Keep"})]);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let config = providers::ProviderConfig {
            id: "custom".into(),
            model: "owned".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let (ready, accepted) = mpsc::channel();
        let peer = thread::spawn(move || {
            let until = Instant::now() + Duration::from_secs(6);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(Instant::now() < until);
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            request(&mut socket);
            ready.send(()).unwrap();
            let mut buffer = [0; 16];
            match socket.read(&mut buffer) {
                Ok(0) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                    ) => {}
                result => panic!("Summary socket was not closed: {result:?}"),
            }
        });
        let rules = fixture.rules.clone();
        let summary = thread::spawn(move || {
            rules.summarize(
                config,
                messages(),
                128000,
                8000,
                0,
                Default::default(),
                None,
                "manual",
            )
        });
        accepted.recv_timeout(Duration::from_secs(6)).unwrap();
        fixture.rules.context.runtime.shutdown_blocking().unwrap();
        assert!(summary.join().unwrap().is_err());
        peer.join().unwrap();
        assert_eq!(fixture.rules.context.runtime.task_count(), 0);
        assert!(!fixture.post.load(Ordering::Acquire));
    }
    #[core::prelude::v1::test]
    fn source_empty_boundary_runs_no_hooks_and_plain_chat_has_no_rule_effects() {
        for empty in [true, false] {
            let mut fixture =
                Fixture::new(vec![json!({"type":"deny","reason":"Not in plain Chat"})]);
            let originals = if empty {
                vec![
                    json!({"role":"user","content":"Pending"}),
                    json!({"role":"assistant","steps":[]}),
                ]
            } else {
                messages()
            };
            if !empty {
                fixture.rules.context.eligible = false;
            }
            let (config, model) = peer(if empty { vec![] } else { vec![answer()] });
            let prepared = fixture
                .rules
                .summarize(
                    config,
                    originals.clone(),
                    128000,
                    8000,
                    0,
                    Default::default(),
                    None,
                    "manual",
                )
                .unwrap();
            assert!(!prepared.blocked);
            assert!(prepared.activity.is_none());
            assert!(
                prepared
                    .commit(&originals, |messages| fixture.save(messages))
                    .unwrap()
            );
            let requests = model.join().unwrap();
            assert_eq!(requests.len(), usize::from(!empty));
            assert!(!fixture.post.load(Ordering::Acquire));
            if empty {
                let expected = source(json!([{"messages":originals,"manual":true}]));
                assert_eq!(expected[0]["events"], json!([]));
                assert_eq!(expected[0]["ok"], true);
            }
        }
    }
}
