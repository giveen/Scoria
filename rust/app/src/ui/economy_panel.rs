use super::*;
use scoria::economy::{Economy, Plan};

impl Scoria {
    pub(super) fn economy_values(&self) -> anyhow::Result<(Economy, u64, u8)> {
        let economy = Economy::load(&self.store)?;
        let chat = self
            .library
            .chats
            .iter()
            .find(|chat| Some(&chat.id) == self.active.as_ref());
        let value = chat
            .and_then(|chat| chat.extra.get("economy"))
            .and_then(Value::as_u64)
            .unwrap_or(economy.value);
        let ghost = chat
            .and_then(|chat| chat.extra.get("ghost"))
            .and_then(Value::as_u64)
            .and_then(|ghost| u8::try_from(ghost).ok())
            .unwrap_or(economy.ghost);
        Ok((economy, value, ghost))
    }
    pub(super) fn economy_plan(&self) -> anyhow::Result<(Plan, u8)> {
        let (economy, value, ghost) = self.economy_values()?;
        let resolved = self.resolved_model();
        let model = resolved.as_ref().unwrap_or(&Value::Null);
        let window = scoria::model_catalog::window_tokens(
            std::slice::from_ref(model),
            model["id"].as_str().unwrap_or(""),
        );
        let base = (self.prefs.instructions.encode_utf16().count() as f64 / 3.2).ceil() as u64;
        Ok((
            economy.limit(
                model,
                if ghost > 0 { 0 } else { value },
                window,
                base,
                &Value::Null,
            ),
            ghost,
        ))
    }
    pub(super) fn set_economy(&mut self, value: u64, ghost: u8) {
        if self.read_only {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let (mut economy, _, _) = self.economy_values()?;
            if ghost > 0 {
                let resolved = self.resolved_model();
                let model = resolved.as_ref().unwrap_or(&Value::Null);
                let window = scoria::model_catalog::window_tokens(
                    std::slice::from_ref(model),
                    model["id"].as_str().unwrap_or(""),
                );
                if !Economy::ghost_fits(ghost, window, 0, 0) {
                    anyhow::bail!("This model's context window cannot fit this Ghost Max level.");
                }
            }
            economy.set(value, ghost);
            economy.save(&self.store)?;
            if let Some(chat) = self
                .library
                .chats
                .iter_mut()
                .find(|chat| Some(&chat.id) == self.active.as_ref())
            {
                chat.extra.insert("economy".into(), json!(economy.value));
                chat.extra.insert("ghost".into(), json!(economy.ghost));
            }
            self.persist();
            Ok(())
        })();
        if let Err(error) = result {
            self.status = error.to_string();
        }
    }

    pub(super) fn compact_now(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.read_only || self.conversation.messages.is_empty() {
            return;
        }
        if self
            .active
            .as_ref()
            .is_some_and(|id| self.routines.chat_busy(id))
        {
            self.status = "Wait for the routine to finish before compacting this chat.".into();
            return;
        }
        let Some(mut config) = self
            .shared_providers
            .lock()
            .ok()
            .and_then(|providers| providers.get(&self.pane_provider).cloned())
        else {
            self.status = "Choose a connected provider before compacting.".into();
            return;
        };
        if matches!(config.id.as_str(), "fixture" | "copilot" | "antigravity") {
            self.status = "This provider cannot compact conversations yet.".into();
            return;
        }
        let model = self
            .models
            .iter()
            .find(|model| model["id"] == self.pane_model);
        config.model = model
            .and_then(|model| model["api"].as_str())
            .unwrap_or_else(|| {
                self.pane_model
                    .strip_prefix(&format!("{}:", config.id))
                    .unwrap_or(&self.pane_model)
            })
            .into();
        if config.model.is_empty() {
            self.status = "Choose a model before compacting.".into();
            return;
        }
        let window = model
            .and_then(|model| model["context"].as_u64())
            .unwrap_or(128_000);
        let output = model
            .and_then(|model| model["output"].as_u64())
            .unwrap_or(8000);
        let ghost = match self.economy_values() {
            Ok((_, _, ghost)) => ghost,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let messages = self.conversation.messages.clone();
        let auth = self.auth.service.clone();
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        self.busy = true;
        self.status = "Compacting conversation…".into();
        self.overlay = None;
        let usage = scoria::usage::Usage(self.store.clone());
        let usage_name = model
            .and_then(|model| model["name"].as_str())
            .map(str::to_owned);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = (|| -> anyhow::Result<Value> {
                let mut options = providers::CompletionOptions {
                    usage: Some(usage),
                    usage_name,
                    ..Default::default()
                };
                if config.id == "chatgpt" {
                    config.base_url = "https://chatgpt.com/backend-api/codex".into();
                    options.account = Some(
                        auth.as_ref()
                            .ok_or_else(|| anyhow::anyhow!("ChatGPT sign-in is unavailable"))?
                            .credentials(&cancel)?
                            .responses_credentials(),
                    );
                } else if config.api_key.is_empty()
                    && !matches!(config.id.as_str(), "custom" | "local" | "basalt")
                {
                    config.api_key = providers::credential_get(&config.id)?.unwrap_or_default();
                }
                scoria::compaction::summarize(
                    &config, &messages, window, output, ghost, &options, &cancel,
                )
            })()
            .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
        cx.spawn(async move|this,cx|{
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                match rx.try_recv(){
                    Ok(result)=>{let _=this.update(cx,|this,cx|{
                        this.busy=false;
                        match result {
                            Ok(marker)=>{
                                this.conversation.messages.push(marker);
                                this.conversation.tokens=scoria::compaction::estimate(&scoria::compaction::history(&this.conversation.messages));
                                this.status.clear();this.persist();
                            }
                            Err(error)=>this.status=error,
                        }
                        cx.notify();
                    });break;}
                    Err(mpsc::TryRecvError::Disconnected)=>{let _=this.update(cx,|this,cx|{this.busy=false;this.status="Summary worker ended without a result. The conversation was preserved.".into();cx.notify();});break;}
                    Err(mpsc::TryRecvError::Empty)=>{}
                }
            }
        }).detach();
    }

    pub(super) fn economy_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let values = self.economy_values();
        let mut body = vec![
            div()
                .flex()
                .justify_between()
                .child(self.label("Economy"))
                .child(self.button("close-economy", "×", Command::Close, cx))
                .into_any_element(),
        ];
        match values {
            Err(error) => body.push(self.hint(error.to_string())),
            Ok((economy, value, ghost)) => {
                body.push(self.hint("Keep less of the distant past in context. The complete conversation stays saved."));
                for (index, size) in scoria::economy::STOPS.into_iter().enumerate() {
                    body.push(self.button_colored(
                        format!("economy-size-{index}"),
                        if size == 0 {
                            "Full context".into()
                        } else {
                            format!("{}K tokens", size / 1000)
                        },
                        Command::EconomySize(size, 0),
                        if ghost == 0 && value == size {
                            p.accent
                        } else {
                            p.text
                        },
                        cx,
                    ));
                }
                body.push(self.label("Ghost Max"));
                body.push(
                    self.hint("Keep a fuller memory and more recent turns after compaction."),
                );
                body.push(
                    div()
                        .flex()
                        .children([1, 2].map(|level| {
                            self.button_colored(
                                format!("ghost-{level}"),
                                format!("Level {level}"),
                                Command::EconomySize(0, level),
                                if ghost == level { p.accent } else { p.text },
                                cx,
                            )
                        }))
                        .into_any_element(),
                );
                if let Ok((plan, _)) = self.economy_plan() {
                    if plan.window > 0 {
                        body.push(self.hint(format!(
                            "Context budget: {}K tokens{}",
                            plan.limit / 1000,
                            if plan.manual {
                                " · manual compaction"
                            } else {
                                ""
                            }
                        )));
                    }
                    if economy.compact_at == 0. {
                        body.push(self.hint("Automatic compaction is off."));
                    }
                }
                body.push(self.button(
                    "compact-now",
                    "Compact conversation now",
                    Command::CompactNow,
                    cx,
                ));
            }
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_end()
            .justify_center()
            .pb(design(120.))
            .pl(design(if self.sidebar_shown() { 240. } else { 0. }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.command(Command::Close, window, cx)),
            )
            .child(
                div()
                    .id("economy-panel")
                    .w(design(380.))
                    .max_h(design(620.))
                    .overflow_y_scroll()
                    .p(design(20.))
                    .flex()
                    .flex_col()
                    .gap(design(10.))
                    .rounded(design(24.))
                    .bg(rgb(p.surface))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .children(body),
            )
            .into_any_element()
    }
}
