use super::*;
use gpui::{Animation, AnimationExt};

impl Scoria {
    fn mcp_danger(&self) -> u32 {
        if self.palette().surface == 0xffffff {
            0xd63028
        } else if self.prefs.theme == "basalt" {
            0xd93a5b
        } else {
            0xff7369
        }
    }
    fn mcp_focus_shadows(&self) -> Vec<BoxShadow> {
        [(rgb(self.palette().surface), 2.), (self.mcp_ink(89), 4.)]
            .into_iter()
            .map(|(color, spread)| BoxShadow {
                color: color.into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(spread * self.size_state.zoom),
                inset: false,
            })
            .collect()
    }
    pub(super) fn mcp_lead(&self) -> AnyElement {
        div()
            .mb(design(4.))
            .text_size(design(13.5))
            .line_height(design(20.))
            .text_color(self.mcp_ink(166))
            .child(self.t("settings.mcp.lead"))
            .into_any_element()
    }
    fn mcp_ink(&self, alpha: u32) -> Rgba {
        let foreground = if self.palette().surface == 0xffffff {
            0
        } else if self.prefs.theme == "basalt" {
            0xe9ecee
        } else {
            0xffffff
        };
        rgba((foreground << 8) | alpha)
    }
    pub(super) fn mcp_toolbar(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        div()
            .flex()
            .flex_wrap()
            .gap(design(8.))
            .mb(design(14.))
            .children(
                [
                    ("add", "settings.mcp.add", McpCommand::Add, true),
                    ("import", "settings.mcp.import", McpCommand::Edit, false),
                    (
                        "discover",
                        "settings.mcp.discover",
                        McpCommand::Discover,
                        false,
                    ),
                ]
                .into_iter()
                .map(|(id, key, command, primary)| {
                    let focus = self.mcp.controls.get(&format!("mcp-{id}")).cloned();
                    div()
                        .id(SharedString::from(format!("mcp-{id}")))
                        .when_some(focus.clone(), |s, focus| s.track_focus(&focus))
                        .tab_stop(true)
                        .role(Role::Button)
                        .aria_label(self.t(key))
                        .flex()
                        .items_center()
                        .h(design(34.))
                        .px(design(16.))
                        .rounded(design(17.))
                        .bg(if primary {
                            rgb(p.accent)
                        } else {
                            self.mcp_ink(18)
                        })
                        .text_color(if primary {
                            rgb(p.on_accent)
                        } else {
                            self.mcp_ink(235)
                        })
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(design(13.5))
                        .line_height(design(20.25))
                        .cursor_pointer()
                        .hover(|style| {
                            style.bg(if primary {
                                rgb(p.accent)
                            } else {
                                self.mcp_ink(28)
                            })
                        })
                        .focus_visible(|style| style.shadow(self.mcp_focus_shadows()))
                        .on_click(cx.listener({
                            let command = command.clone();
                            move |this, _, window, cx| {
                                if let Some(focus) = &focus {
                                    window.focus(focus, cx);
                                }
                                this.command(Command::Mcp(command.clone()), window, cx)
                            }
                        }))
                        .child(self.t(key))
                }),
            )
            .into_any_element()
    }
    pub(super) fn sync_mcp_controls(&mut self, cx: &mut Context<Self>) {
        if self.mcp.mono.is_empty() {
            let candidates: &[&str] = if cfg!(target_os = "windows") {
                &["Consolas", "Cascadia Mono"]
            } else if cfg!(target_os = "macos") {
                &["Menlo", "SF Mono", "Monaco"]
            } else {
                &["DejaVu Sans Mono", "Liberation Mono"]
            };
            let names = cx.text_system().all_font_names();
            self.mcp.mono = SharedString::from(
                candidates
                    .iter()
                    .find(|family| names.iter().any(|name| name.eq_ignore_ascii_case(family)))
                    .copied()
                    .unwrap_or("monospace")
                    .to_owned(),
            );
        }
        let mut keys = [
            "mcp-add",
            "mcp-import",
            "mcp-discover",
            "mcp-discover-close",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        for config in self.mcp.configs.iter() {
            for action in [
                "enabled",
                "inspect",
                "refresh",
                "edit",
                "remove",
                "remove-cancel",
            ] {
                keys.push(format!("mcp-{action}-{}", config.id));
            }
            for tab in ["tools", "resources", "prompts"] {
                keys.push(format!("mcp-tab-{}-{tab}", config.id));
            }
            if let Some(runtime) = self.mcp.snapshots.get(&config.id) {
                for (kind, action) in [("tools", "tool"), ("resources", "read")] {
                    for (index, item) in runtime[kind].as_array().into_iter().flatten().enumerate()
                    {
                        keys.push(format!(
                            "mcp-{action}-{}-{index}-{}",
                            config.id,
                            item["name"]
                                .as_str()
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| item["uri"].as_str().unwrap_or(""))
                        ));
                    }
                }
            }
        }
        for index in 0..self.mcp.discovered.len() {
            keys.push(format!("mcp-discovered-{index}"));
        }
        let keys = keys.into_iter().collect::<std::collections::BTreeSet<_>>();
        self.mcp.controls.retain(|key, _| keys.contains(key));
        for key in keys {
            self.mcp
                .controls
                .entry(key)
                .or_insert_with(|| cx.focus_handle().tab_stop(true).tab_index(0));
        }
    }
    pub(super) fn mcp_discover(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.mcp.discover_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        self.mcp.form = None;
        self.mcp.editor = false;
        self.mcp.discover_open = !self.mcp.discover_open;
        self.mcp.discover_epoch = self.mcp.discover_epoch.wrapping_add(1);
        if !self.mcp.discover_open {
            return;
        }
        self.mcp.discover_busy = true;
        self.mcp.discovered.clear();
        let epoch = self.mcp.discover_epoch;
        let home = dirs::home_dir();
        let configs = self.mcp.configs.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        self.mcp.discover_cancel = Some(cancelled.clone());
        self.mcp.requests.0.push(cancelled.clone());
        let owner = cancelled.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = home
                .ok_or_else(|| anyhow::anyhow!("Home directory is unavailable"))
                .and_then(|home| scoria::mcp::settings::discover(&home, &configs, &cancelled))
                .map_err(|e| e.to_string());
            let _ = tx.send(result);
        });
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                match rx.try_recv() {
                    Ok(result) => {
                        let _ = this.update(cx, |this, cx| {
                            this.mcp
                                .requests
                                .0
                                .retain(|cancel| !Arc::ptr_eq(cancel, &owner));
                            if this.mcp.discover_epoch != epoch || !this.mcp.discover_open {
                                return;
                            }
                            this.mcp.discover_busy = false;
                            this.mcp.discover_cancel = None;
                            match result {
                                Ok(items) => this.mcp.discovered = items,
                                Err(error) => this.status = error,
                            }
                            cx.notify();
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

    fn mcp_pill(&self, text: impl Into<SharedString>, warn: bool) -> AnyElement {
        div()
            .flex()
            .items_center()
            .h(design(20.))
            .px(design(8.))
            .rounded_full()
            .bg(if warn {
                rgba((self.mcp_danger() << 8) | 31)
            } else {
                self.mcp_ink(15)
            })
            .text_color(if warn {
                rgb(self.mcp_danger())
            } else {
                self.mcp_ink(166)
            })
            .text_size(design(11.5))
            .line_height(design(11.5))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text.into())
            .into_any_element()
    }
    fn mcp_action(
        &self,
        id: String,
        label: String,
        command: McpCommand,
        active: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tab = id.starts_with("mcp-tab-");
        let large = id.starts_with("mcp-discover");
        let primary = matches!(&command, McpCommand::Discovered(_)) && active;
        let danger = matches!(&command, McpCommand::Remove(_)) && active;
        let focus = self.mcp.controls.get(&id).cloned();
        let click_focus = focus.clone();
        div()
            .id(SharedString::from(id))
            .aria_label(label.clone())
            .when_some(focus, |s, focus| {
                s.track_focus(&focus).tab_stop(true).role(Role::Button)
            })
            .flex()
            .items_center()
            .h(design(if tab {
                26.
            } else if large {
                34.
            } else {
                30.
            }))
            .px(design(if tab {
                10.
            } else if large {
                16.
            } else {
                12.
            }))
            .rounded(design(if tab {
                9.
            } else if large {
                17.
            } else {
                15.
            }))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(design(if large { 13.5 } else { 12.5 }))
            .line_height(design(if large { 20.25 } else { 18.75 }))
            .text_color(if danger {
                rgb(self.mcp_danger())
            } else if primary {
                rgb(self.palette().on_accent)
            } else {
                self.mcp_ink(if !tab || active { 235 } else { 166 })
            })
            .bg(if danger {
                rgba((self.mcp_danger() << 8) | 36)
            } else if primary {
                rgb(self.palette().accent)
            } else {
                self.mcp_ink(if tab { if active { 20 } else { 0 } } else { 18 })
            })
            .cursor_pointer()
            .focus_visible(|style| style.shadow(self.mcp_focus_shadows()))
            .hover(|s| {
                s.bg(if danger {
                    rgba((self.mcp_danger() << 8) | 56)
                } else if primary {
                    rgb(self.palette().accent)
                } else {
                    self.mcp_ink(28)
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(focus) = &click_focus {
                    window.focus(focus, cx);
                }
                this.command(Command::Mcp(command.clone()), window, cx)
            }))
            .child(label)
            .into_any_element()
    }
    fn mcp_switch(
        &self,
        id: String,
        name: String,
        on: bool,
        command: McpCommand,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette();
        let scale = if id.starts_with("mcp-tool-") {
            0.82
        } else {
            1.
        };
        let focus = self.mcp.controls.get(&id).cloned();
        let click_focus = focus.clone();
        let track = div()
            .id(SharedString::from(id))
            .when_some(focus, |s, focus| s.track_focus(&focus).tab_stop(true))
            .role(Role::Switch)
            .aria_label(name)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex()
            .items_center()
            .w(design(40. * scale))
            .h(design(24. * scale))
            .px(design(3. * scale))
            .rounded_full()
            .bg(if on { rgb(p.accent) } else { self.mcp_ink(36) })
            .when(on, |s| s.justify_end())
            .cursor_pointer()
            .focus_visible(|style| style.shadow(self.mcp_focus_shadows()))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(focus) = &click_focus {
                    window.focus(focus, cx);
                }
                this.command(Command::Mcp(command.clone()), window, cx)
            }))
            .child(div().size(design(18. * scale)).rounded_full().bg(if on {
                rgb(p.on_accent)
            } else {
                self.mcp_ink(230)
            }))
            .into_any_element();
        div()
            .flex()
            .items_center()
            .justify_end()
            .flex_shrink_0()
            .w(design(40.))
            .h(design(24.))
            .child(track)
            .into_any_element()
    }

    pub(super) fn mcp_discovery_view(&self, cx: &Context<Self>) -> AnyElement {
        let mut rows = vec![
            div()
                .flex()
                .items_center()
                .justify_between()
                .mb(design(10.))
                .child(self.label(self.t("settings.mcp.discoverTitle")))
                .child(self.mcp_action(
                    "mcp-discover-close".into(),
                    self.t("settings.mcp.close"),
                    McpCommand::Discover,
                    false,
                    cx,
                ))
                .into_any_element(),
        ];
        if self.mcp.discover_busy {
            rows.push(self.hint(self.t("settings.mcp.discovering")));
        } else if self.mcp.discovered.is_empty() {
            rows.push(self.hint(self.t("settings.mcp.discoverNone")));
        }
        for (index, item) in self.mcp.discovered.iter().enumerate() {
            let added = item["alreadyAdded"] == true;
            let target = if let Some(url) = item["url"].as_str().filter(|s| !s.is_empty()) {
                url.to_owned()
            } else {
                std::iter::once(item["command"].as_str().unwrap_or(""))
                    .chain(
                        item["args"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str),
                    )
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(design(12.))
                    .when(index > 0, |s| {
                        s.pt(design(10.))
                            .border_t_1()
                            .border_color(self.mcp_ink(13))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(design(6.))
                                    .text_size(design(13.5))
                                    .line_height(design(20.25))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(item["name"].as_str().unwrap_or("").to_owned())
                                    .child(self.mcp_pill(
                                        item["source"].as_str().unwrap_or("").to_owned(),
                                        false,
                                    ))
                                    .child(self.mcp_pill(
                                        item["transport"].as_str().unwrap_or("").to_owned(),
                                        false,
                                    )),
                            )
                            .child(
                                div()
                                    .mt(design(5.))
                                    .text_size(design(12.))
                                    .line_height(design(16.8))
                                    .font_family(self.mcp.mono.clone())
                                    .text_color(self.mcp_ink(166))
                                    .child(target),
                            ),
                    )
                    .child(self.mcp_action(
                        format!("mcp-discovered-{index}"),
                        self.t(if added {
                            "settings.mcp.added"
                        } else {
                            "settings.mcp.addOne"
                        }),
                        McpCommand::Discovered(index),
                        !added,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .pt(design(20.))
            .pb(design(18.))
            .border_t_1()
            .border_color(self.mcp_ink(15))
            .children(rows)
            .into_any_element()
    }

    pub(super) fn mcp_server_card(&self, config: &McpConfig, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let empty = json!({});
        let runtime = self
            .mcp
            .snapshots
            .get(&config.id)
            .map(Arc::as_ref)
            .unwrap_or(&empty);
        let card = scoria::mcp::settings::card(config, runtime);
        let state = runtime["status"].as_str().unwrap_or("disconnected");
        let connected = state == "connected";
        let dot = div()
            .size(design(8.))
            .rounded_full()
            .bg(match state {
                "connected" => rgb(0x34c759),
                "error" => rgb(self.mcp_danger()),
                "connecting" => rgb(p.accent),
                _ => self.mcp_ink(64),
            })
            .when(matches!(state, "connected" | "error"), |dot| {
                dot.shadow(vec![BoxShadow {
                    color: rgba(if state == "connected" {
                        0x34c75929
                    } else {
                        (self.mcp_danger() << 8) | 41
                    })
                    .into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3. * self.size_state.zoom),
                    inset: false,
                }])
            });
        let dot = if state == "connecting" && !cx.reduce_motion() {
            dot.with_animation(
                SharedString::from(format!("mcp-pulse-{}", config.id)),
                Animation::new(Duration::from_millis(1200)).repeat(),
                |element, phase| {
                    let progress = if phase <= 0.5 {
                        phase * 2.
                    } else {
                        (1. - phase) * 2.
                    };
                    element.opacity(
                        0.4 + 0.6
                            * scoria::scrollbar::cubic_bezier(progress as f64, 0.42, 0., 0.58, 1.)
                                as f32,
                    )
                },
            )
            .into_any_element()
        } else {
            dot.into_any_element()
        };
        let mut head = div()
            .flex()
            .items_center()
            .gap(design(8.))
            .child(dot)
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(config.name.clone()),
            )
            .child(self.mcp_pill(card["transport"].as_str().unwrap_or("").to_owned(), false));
        if let Some(version) = card["version"].as_str().filter(|s| !s.is_empty()) {
            head = head.child(self.mcp_pill(version.to_owned(), false));
        }
        head = head
            .child(
                div()
                    .text_size(design(12.5))
                    .text_color(self.mcp_ink(166))
                    .child(self.t(&format!("settings.mcp.status.{state}"))),
            )
            .child(div().flex_1())
            .child(self.mcp_switch(
                format!("mcp-enabled-{}", config.id),
                config.name.clone(),
                config.enabled,
                McpCommand::Enabled(config.id.clone(), !config.enabled),
                cx,
            ));
        let mut rows = vec![
            head.into_any_element(),
            div()
                .mt(design(5.))
                .text_size(design(12.))
                .line_height(design(16.8))
                .font_family(self.mcp.mono.clone())
                .text_color(self.mcp_ink(166))
                .child(card["target"].as_str().unwrap_or("").to_owned())
                .into_any_element(),
        ];
        if let Some(error) = runtime["error"].as_str().filter(|s| !s.is_empty()) {
            rows.push(
                div()
                    .mt(design(8.))
                    .mr(design(16.))
                    .w_full()
                    .max_w(design(260.))
                    .min_h(design(18.))
                    .text_size(design(13.))
                    .line_height(design(18.))
                    .text_align(TextAlign::Right)
                    .text_color(rgb(self.mcp_danger()))
                    .child(error.to_owned())
                    .into_any_element(),
            );
        }
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(design(8.))
            .mt(design(12.))
            .child(self.mcp_action(
                format!("mcp-inspect-{}", config.id),
                self.t("settings.mcp.inspect").replace(
                    "{tools}",
                    &format!("{}/{}", card["enabledTools"], card["tools"]),
                ),
                McpCommand::Inspect(config.id.clone()),
                false,
                cx,
            ))
            .child(self.mcp_action(
                format!("mcp-refresh-{}", config.id),
                if !config.trusted {
                    "Trust and connect".into()
                } else {
                    self.t(if connected {
                        "settings.mcp.refresh"
                    } else {
                        "settings.mcp.connect"
                    })
                },
                if connected {
                    McpCommand::Refresh(config.id.clone())
                } else {
                    McpCommand::Connect(config.id.clone())
                },
                false,
                cx,
            ))
            .child(self.mcp_action(
                format!("mcp-edit-{}", config.id),
                self.t("settings.mcp.edit"),
                McpCommand::EditServer(config.id.clone()),
                false,
                cx,
            ));
        if self.mcp.confirm_remove.as_ref() == Some(&config.id) {
            actions = actions
                .child(self.mcp_action(
                    format!("mcp-remove-{}", config.id),
                    self.t("settings.mcp.removeYes"),
                    McpCommand::Remove(config.id.clone()),
                    true,
                    cx,
                ))
                .child(self.mcp_action(
                    format!("mcp-remove-cancel-{}", config.id),
                    self.t("settings.mcp.cancel"),
                    McpCommand::CancelRemove,
                    false,
                    cx,
                ));
        } else {
            actions = actions.child(self.mcp_action(
                format!("mcp-remove-{}", config.id),
                self.t("settings.mcp.remove"),
                McpCommand::Remove(config.id.clone()),
                false,
                cx,
            ));
        }
        rows.push(actions.into_any_element());
        if self.mcp.expanded.contains(&config.id) {
            rows.push(self.mcp_drawer(config, runtime, cx));
        }
        div()
            .flex()
            .flex_col()
            .pt(design(20.))
            .pb(design(18.))
            .gap(design(0.))
            .children(rows)
            .into_any_element()
    }

    fn mcp_drawer(&self, config: &McpConfig, runtime: &Value, cx: &Context<Self>) -> AnyElement {
        let tab = self
            .mcp
            .tabs
            .get(&config.id)
            .map(String::as_str)
            .unwrap_or("tools");
        let mut rows = vec![
            div()
                .flex()
                .gap(design(6.))
                .pb(design(8.))
                .border_b_1()
                .border_color(self.mcp_ink(15))
                .children(["tools", "resources", "prompts"].into_iter().map(|name| {
                    self.mcp_action(
                        format!("mcp-tab-{}-{name}", config.id),
                        format!(
                            "{} ({})",
                            self.t(&format!("settings.mcp.{name}")),
                            runtime[name].as_array().map_or(0, Vec::len)
                        ),
                        McpCommand::Tab(config.id.clone(), name.into()),
                        tab == name,
                        cx,
                    )
                }))
                .into_any_element(),
        ];
        let items = runtime[tab]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        if items.is_empty() {
            rows.push(self.hint(self.t(match tab {
                "resources" => "settings.mcp.noResources",
                "prompts" => "settings.mcp.noPrompts",
                _ => "settings.mcp.noTools",
            })));
        }
        for (index, item) in items.iter().enumerate() {
            let name = item["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| item["uri"].as_str().unwrap_or(""));
            let mut info = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(design(6.))
                .child(
                    div()
                        .font_family(self.mcp.mono.clone())
                        .text_size(design(12.5))
                        .line_height(design(18.75))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                );
            if tab == "tools" {
                for (flag, label, warn) in [
                    ("readOnlyHint", "read-only", false),
                    ("destructiveHint", "destructive", true),
                ] {
                    if scoria::localization::js_truthy(&item["annotations"][flag]) {
                        info = info.child(self.mcp_pill(label, warn));
                    }
                }
            }
            if tab == "resources"
                && let Some(mime) = item["mimeType"].as_str().filter(|s| !s.is_empty())
            {
                info = info.child(self.mcp_pill(mime.to_owned(), false));
            }
            if tab == "prompts" {
                for arg in item["arguments"].as_array().into_iter().flatten() {
                    info = info.child(self.mcp_pill(
                        format!(
                            "{}{}",
                            arg["name"].as_str().unwrap_or(""),
                            if scoria::localization::js_truthy(&arg["required"]) {
                                "*"
                            } else {
                                ""
                            }
                        ),
                        false,
                    ));
                }
            }
            let description = item[if tab == "resources" {
                "uri"
            } else {
                "description"
            }]
            .as_str()
            .unwrap_or("");
            let mut row =
                div()
                    .flex()
                    .items_start()
                    .justify_between()
                    .gap(design(12.))
                    .when(index > 0, |s| {
                        s.pt(design(10.))
                            .border_t_1()
                            .border_color(self.mcp_ink(13))
                    })
                    .child(div().flex_1().min_w_0().child(info).when(
                        !description.is_empty(),
                        |s| {
                            s.child(
                                div()
                                    .mt(design(3.))
                                    .text_size(design(12.5))
                                    .line_height(design(18.125))
                                    .text_color(self.mcp_ink(166))
                                    .child(description.to_owned()),
                            )
                        },
                    ));
            if tab == "tools" {
                let on = !config
                    .disabled_tools
                    .iter()
                    .any(|disabled| disabled == name);
                row = row.child(self.mcp_switch(
                    format!("mcp-tool-{}-{index}-{name}", config.id),
                    name.into(),
                    on,
                    McpCommand::ToolEnabled(config.id.clone(), name.into(), !on),
                    cx,
                ));
            }
            if tab == "resources" {
                row = row.child(self.mcp_action(
                    format!("mcp-read-{}-{index}-{name}", config.id),
                    self.t("settings.mcp.read"),
                    McpCommand::Read(config.id.clone(), item["uri"].as_str().unwrap_or("").into()),
                    false,
                    cx,
                ));
            }
            rows.push(row.into_any_element());
        }
        if tab == "resources"
            && let Some(text) = self.mcp.previews.get(&config.id)
        {
            rows.push(
                div()
                    .id(SharedString::from(format!("mcp-preview-{}", config.id)))
                    .max_h(design(220.))
                    .overflow_y_scroll()
                    .mt(design(8.))
                    .py(design(10.))
                    .px(design(12.))
                    .rounded(design(10.))
                    .bg(self.mcp_ink(13))
                    .font_family(self.mcp.mono.clone())
                    .text_size(design(12.))
                    .child(text.clone())
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .mt(design(14.))
            .py(design(12.))
            .px(design(14.))
            .gap(design(10.))
            .rounded(design(14.))
            .bg(self.mcp_ink(8))
            .shadow(vec![BoxShadow {
                color: self.mcp_ink(15).into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(self.size_state.zoom),
                inset: true,
            }])
            .children(rows)
            .into_any_element()
    }
}
