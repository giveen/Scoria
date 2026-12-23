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
        let rules = match self.compaction_rules(cancel.clone(), cx) {
            Ok(rules) => rules,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        let active = self.active.clone();
        let owner = cancel.clone();
        self.busy = true;
        self.status = "Compacting conversation…".into();
        self.overlay = None;
        let usage = scoria::usage::Usage(self.store.clone());
        let usage_name = model
            .and_then(|model| model["name"].as_str())
            .map(str::to_owned);
        let options = providers::CompletionOptions {
            usage: Some(usage),
            usage_name,
            effort: Some(self.pane_effort.clone()),
            ..Default::default()
        };
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    rules.summarize(
                        config, messages, window, output, ghost, options, auth, "manual",
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !this.compaction_owner(&active, &owner) {
                    owner.store(true, Ordering::Release);
                    if Arc::ptr_eq(&this.cancel, &owner) {
                        this.busy = false;
                    }
                    return;
                }
                this.busy = false;
                this.status.clear();
                match result {
                    Ok(prepared) => {
                        this.compaction_activity(prepared.activity.as_ref());
                        let before = this.conversation.clone();
                        let current = before.messages.clone();
                        if let Err(error) = prepared.commit(&current, |messages| {
                            this.conversation.messages = messages;
                            this.conversation.tokens = scoria::compaction::estimate(
                                &scoria::compaction::history(&this.conversation.messages),
                            );
                            this.persist_checked()
                        }) {
                            this.conversation = before;
                            this.status = error.to_string();
                        }
                    }
                    Err(error) => this.status = error.to_string(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn economy_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let values = self.economy_values();
        let mut body = Vec::new();
        match values {
            Err(error) => body.push(self.hint(error.to_string())),
            Ok((economy, value, ghost)) => {
                let heading = if ghost > 0 {
                    self.t("economy.ghost")
                } else if value == 0 {
                    "No economy".to_owned()
                } else {
                    format!("{}K economy", value / 1000)
                };
                let frac: f32 = if ghost > 0 {
                    0.85
                } else {
                    match value {
                        0 => 0.0,
                        500_000 => 0.2,
                        300_000 => 0.4,
                        200_000 => 0.6,
                        150_000 => 0.8,
                        _ => 1.0,
                    }
                };
                let angle = std::f32::consts::PI * (0.75 + 1.5 * frac);
                let kx = 60.0 + 42.0 * angle.cos();
                let ky = 60.0 + 42.0 * angle.sin();
                let arc_svg = format!(
                    "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 120 120\" fill=\"none\">\
                     <path d=\"M30.3 89.7A42 42 0 1 1 89.7 89.7\" stroke=\"#{:06x}\" stroke-width=\"10\" stroke-linecap=\"round\"/>\
                     <circle cx=\"{kx:.1}\" cy=\"{ky:.1}\" r=\"7.5\" fill=\"#e2e8f0\" stroke=\"#{:06x}\" stroke-width=\"2\"/>\
                     </svg>",
                    p.border, p.surface
                );
                let mut arc_img = None;
                if let Ok(image) = cx
                    .svg_renderer()
                    .render_single_frame(arc_svg.as_bytes(), 1.)
                {
                    arc_img = Some(image);
                }
                body.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(16.))
                        .when_some(arc_img, |s, image| {
                            s.child(img(image).size(design(96.)).flex_shrink_0())
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(design(4.))
                                .child(
                                    div()
                                        .text_size(design(26.))
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(p.accent))
                                        .child(heading),
                                )
                                .child(self.hint(self.t("economy.lead"))),
                        )
                        .into_any_element(),
                );
                body.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(design(6.))
                        .children(scoria::economy::STOPS.into_iter().enumerate().map(
                            |(index, size)| {
                                let active = ghost == 0 && value == size;
                                div()
                                    .rounded_full()
                                    .bg(rgb(if active { p.accent } else { p.raised }))
                                    .child(self.button_colored(
                                        format!("economy-size-{index}"),
                                        if size == 0 {
                                            "All".into()
                                        } else {
                                            format!("{}K", size / 1000)
                                        },
                                        Command::EconomySize(size, 0),
                                        if active { p.on_accent } else { p.text },
                                        cx,
                                    ))
                                    .into_any_element()
                            },
                        ))
                        .into_any_element(),
                );
                body.push(
                    div()
                        .flex()
                        .items_center()
                        .gap(design(8.))
                        .child(self.hint(self.t("economy.ghost")))
                        .children([1, 2].map(|level| {
                            let active = ghost == level;
                            div()
                                .rounded_full()
                                .bg(rgb(if active { p.accent } else { p.raised }))
                                .child(
                                    self.button_colored(
                                        format!("ghost-{level}"),
                                        self.t("economy.level")
                                            .replace("{level}", &level.to_string()),
                                        Command::EconomySize(0, level),
                                        if active { p.on_accent } else { p.text },
                                        cx,
                                    ),
                                )
                        }))
                        .into_any_element(),
                );
                if let Ok((plan, _)) = self.economy_plan() {
                    if plan.window > 0 {
                        body.push(
                            div()
                                .w_full()
                                .h(design(4.))
                                .rounded_full()
                                .bg(rgb(p.border))
                                .into_any_element(),
                        );
                        body.push(self.hint(format!(
                            "{}K limit{}",
                            plan.limit / 1000,
                            if plan.manual {
                                " · manual compaction"
                            } else {
                                ""
                            }
                        )));
                    }
                    if economy.compact_at == 0. {
                        body.push(self.hint(self.t("economy.autoOff")));
                    }
                }
                body.push(
                    div()
                        .rounded_full()
                        .border(design(1.))
                        .border_color(rgb(p.border))
                        .bg(rgb(p.raised))
                        .w(design(130.))
                        .flex()
                        .justify_center()
                        .child(self.button(
                            "compact-now",
                            self.t("economy.compactNow"),
                            Command::CompactNow,
                            cx,
                        ))
                        .into_any_element(),
                );
            }
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_end()
            .justify_center()
            .pb(design(120.))
            .pl(design(if self.sidebar_shown() {
                self.sidebar_width()
            } else {
                0.
            }))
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
