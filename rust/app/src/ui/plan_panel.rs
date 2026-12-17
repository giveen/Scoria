use super::*;
use scoria::agent::{PlanContext, plan};
use std::collections::{BTreeSet, VecDeque};

/// Called only on the existing model worker, after resolving this turn's account.
pub(super) fn prepare_reader(
    scope: &mut scoria::agent::AgentContext,
    config: &providers::ProviderConfig,
    completion: &providers::CompletionOptions,
    messages: &[Value],
    cancel: Arc<AtomicBool>,
) -> anyhow::Result<()> {
    let Some(context) = &mut scope.plans else {
        return Ok(());
    };
    context.vision = completion.vision.unwrap_or(true);
    let server_owner = context.bind_commands()?;
    let callbacks = scoria::proof_io::Callbacks {
        servers: server_owner.map(|owner| {
            Arc::new(move |_: Value, control: scoria::proof_io::Control| {
                let owner = owner.clone();
                Box::pin(async move {
                    control.check()?;
                    Ok(json!(owner.ports(&control.cancel, control.deadline)?))
                }) as scoria::proof_io::ReadFuture
            }) as scoria::proof_io::ReadCallback
        }),
        glimpse: Some(scoria::browser::proof::callback(
            scope.private_root.clone(),
            None,
            scope.cwd.clone(),
            scope.private_root.clone(),
        )),
        judge: Some(judge(
            config.clone(),
            completion.clone(),
            plan::judge_request(messages),
        )),
    };
    context.proof = Some(
        match scoria::proof_io::handler(
            scope.cwd.clone(),
            scope.private_root.clone(),
            cancel,
            callbacks,
        ) {
            Ok(handler) => handler,
            Err(error) => {
                let message = error.to_string();
                Arc::new(move |_| anyhow::bail!("Plan proof reader is unavailable: {message}"))
            }
        },
    );
    Ok(())
}
fn judge(
    config: providers::ProviderConfig,
    mut options: providers::CompletionOptions,
    request: String,
) -> scoria::proof_io::ReadCallback {
    options.tools.clear();
    options.copilot_session = None;
    options.copilot_side_job = true;
    options.antigravity_context = None;
    options.antigravity_progress = None;
    options.max_tokens = Some(400);
    options.output_limit = None;
    Arc::new(move |docs, control| {
        let config = config.clone();
        let options = options.clone();
        let request = request.clone();
        Box::pin(async move {
            control.check()?;
            if request.trim().is_empty() {
                return Ok(Value::Null);
            }
            let messages = scoria::plan::proof::judge_messages(
                &json!(request),
                docs.as_array()
                    .ok_or_else(|| anyhow::anyhow!("Plan judge documents must be an array"))?,
            );
            let answer = crate::rule_app::complete(
                config,
                options,
                messages,
                control.cancel.clone(),
                control.deadline,
                None,
            )
            .await?;
            Ok(scoria::plan::proof::verdict(&answer).unwrap_or(Value::Null))
        })
    })
}

pub(super) struct PlanUi {
    contexts: BTreeMap<String, PlanContext>,
    used: VecDeque<String>,
    owner: Option<(String, String)>,
    open: bool,
    unfolded: BTreeSet<String>,
    focus: FocusHandle,
    head_focus: FocusHandle,
    main: Bounds<Pixels>,
    left: Bounds<Pixels>,
    right: Bounds<Pixels>,
    room: f32,
    tight: Option<bool>,
    crowded: bool,
    fit: u64,
    zoom: f32,
}
impl PlanUi {
    pub fn new(cx: &mut Context<Scoria>) -> Self {
        Self {
            contexts: BTreeMap::new(),
            used: VecDeque::new(),
            owner: None,
            open: false,
            unfolded: BTreeSet::new(),
            focus: cx.focus_handle(),
            head_focus: cx.focus_handle(),
            main: Bounds::default(),
            left: Bounds::default(),
            right: Bounds::default(),
            room: 420.,
            tight: None,
            crowded: false,
            fit: 0,
            zoom: 1.,
        }
    }
}
fn ring(total: u64, done: u64, large: bool, finished: bool) -> AnyElement {
    let size = if large { 22. } else { 16. };
    if finished {
        return div().size(design(size)).rounded_full().bg(rgb(0x30d158)).flex().items_center().justify_center().child(svg().data(b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'><path d='M4.8 8.2l2.1 2.1 4.3-4.6' fill='none' stroke='currentColor' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'/></svg>").size(design(size)).text_color(rgb(0))).into_any_element();
    }
    let stroke = if large { 2.4 } else { 2.2 };
    let middle = size / 2.;
    let radius = middle - stroke / 2. - 0.4;
    let cap = stroke / (std::f32::consts::TAU * radius);
    let share = if total == 0 {
        0.
    } else {
        done as f32 / total as f32
    };
    let source = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {size} {size}' fill='none' stroke='currentColor'><circle cx='{middle}' cy='{middle}' r='{radius}' stroke-width='{stroke}' opacity='.2'/><circle cx='{middle}' cy='{middle}' r='{radius}' stroke-width='{stroke}' stroke-dashoffset='{}' stroke-dasharray='{} {}' stroke-linecap='round' opacity='{}' transform='rotate(-90 {middle} {middle})'/></svg>",
        -stroke / 2.,
        (share - cap).max(0.) * (std::f32::consts::TAU * radius),
        std::f32::consts::TAU * radius,
        if done == 0 { 0 } else { 1 }
    );
    svg()
        .data(source.as_bytes())
        .size(design(size))
        .text_color(rgb(0xffffff))
        .into_any_element()
}
fn mark(state: &str, by: &str) -> AnyElement {
    if state == "done" {
        return div().size(design(16.)).rounded_full().when(by!="word",|d|d.bg(rgba(0xffffffd1))).when(by=="word",|d|d.border(design(1.2)).border_color(rgba(0xffffff73))).child(svg().data(b"<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'><path d='M4.8 8.2l2.1 2.1 4.3-4.6' fill='none' stroke='currentColor' stroke-width='1.8' stroke-linecap='round' stroke-linejoin='round'/></svg>").size(design(16.)).text_color(if by=="word"{rgba(0xffffffb3)}else{rgba(0x000000ff)})).into_any_element();
    }
    let inner = if state == "now" {
        "<circle cx='8' cy='8' r='3.2' fill='currentColor'/>"
    } else if state == "dropped" {
        "<path d='M5.2 8h5.6' stroke-opacity='.45' stroke-width='1.4' stroke-linecap='round'/>"
    } else {
        ""
    };
    let source = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16' fill='none' stroke='currentColor' stroke-width='{}'><circle cx='8' cy='8' r='6.9' stroke-opacity='{}' {}/>{inner}</svg>",
        if state == "now" { 1.4 } else { 1.2 },
        if state == "now" {
            1.
        } else if state == "dropped" {
            0.3
        } else {
            0.28
        },
        if state == "dropped" {
            "stroke-dasharray='2.2 2'"
        } else {
            ""
        }
    );
    svg()
        .data(source.as_bytes())
        .size(design(16.))
        .text_color(rgba(0xffffffff))
        .into_any_element()
}
fn trim_contexts(
    contexts: &mut BTreeMap<String, PlanContext>,
    used: &mut VecDeque<String>,
    active: Option<&str>,
) {
    used.retain(|id| contexts.contains_key(id));
    // Chat.trim keeps two idle conversations, besides the displayed/working
    // ones. A live worker's Arc pins its actual journal until that worker exits.
    let stale = used
        .iter()
        .rev()
        .filter(|id| {
            Some(id.as_str()) != active
                && contexts
                    .get(*id)
                    .is_some_and(|c| Arc::strong_count(&c.state) == 1)
        })
        .skip(plan::idle_context_limit())
        .cloned()
        .collect::<Vec<_>>();
    for id in stale {
        if let Some(context) = contexts.remove(&id) {
            context.revoke_commands();
        }
    }
    used.retain(|id| contexts.contains_key(id));
}
impl Scoria {
    pub(super) fn revoke_plan_context(&mut self, id: &str) {
        if let Some(context) = self.plan_ui.contexts.remove(id) {
            context.revoke_commands();
        }
        self.plan_ui.used.retain(|old| old != id);
    }
    pub(super) fn plan_context(&mut self) -> Option<PlanContext> {
        let id = self.active.clone()?;
        self.plan_ui.used.retain(|old| old != &id);
        self.plan_ui.used.push_back(id.clone());
        let context = self.plan_ui.contexts.entry(id.clone()).or_default();
        context.chat = id;
        Some(context.clone())
    }
    fn plan_current_view(&self) -> Option<Value> {
        if self.plain_chat()
            || self.quick.is_quick
            || self.protection_changing.load(Ordering::Acquire)
        {
            return None;
        }
        let id = self.active.as_ref()?;
        if self
            .library
            .chats
            .iter()
            .find(|c| &c.id == id)
            .is_some_and(|c| {
                c.extra
                    .get("lock")
                    .is_some_and(scoria::localization::js_truthy)
            })
            && !self.unlocked.contains_key(id)
        {
            return None;
        }
        plan::view(
            &self.conversation.messages,
            self.busy,
            self.ask.active(),
            self.pending_approval.is_some(),
        )
    }
    fn plan_owner(&self) -> Option<(String, String)> {
        let view = self.plan_current_view()?;
        Some((
            self.active.clone()?,
            view["plan"]["id"].as_str().unwrap_or_default().into(),
        ))
    }
    fn plan_click_valid(&self, owner: &(String, String)) -> bool {
        self.plan_owner().as_ref() == Some(owner)
            && self.settings.is_none()
            && self.overlay.is_none()
            && !self.photo.active()
    }
    fn open_plan(&mut self, owner: &(String, String), window: &mut Window, cx: &mut Context<Self>) {
        if self.plan_click_valid(owner) {
            self.plan_ui.open = true;
            window.focus(&self.plan_ui.head_focus, cx);
            let weak = cx.entity().downgrade();
            let owner = owner.clone();
            window.on_next_frame(move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.plan_ui.open && this.plan_click_valid(&owner) {
                        window.focus(&this.plan_ui.head_focus, cx);
                    }
                });
            });
            cx.notify();
        }
    }
    fn fold_plan(&mut self, owner: &(String, String), key: &str, cx: &mut Context<Self>) {
        if self.plan_click_valid(owner) {
            if !self.plan_ui.unfolded.remove(key) {
                self.plan_ui.unfolded.insert(key.into());
            }
            cx.notify();
        }
    }
    pub(super) fn close_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.plan_ui.open {
            self.plan_ui.open = false;
            window.focus(&self.plan_ui.focus, cx);
            cx.notify();
            true
        } else {
            false
        }
    }
    pub(super) fn sync_plan(&mut self, cx: &mut Context<Self>) {
        self.plan_ui.contexts.retain(|id, context| {
            let keep = self.library.chats.iter().any(|chat| {
                &chat.id == id
                    && (!chat
                        .extra
                        .get("lock")
                        .is_some_and(scoria::localization::js_truthy)
                        || self.unlocked.contains_key(id))
            });
            if !keep {
                context.revoke_commands();
            }
            keep
        });
        let owner = self.plan_owner();
        if owner != self.plan_ui.owner {
            if let Some((id, _)) = &owner {
                self.plan_ui.used.retain(|old| old != id);
                self.plan_ui.used.push_back(id.clone());
            }
            self.plan_ui.owner = owner;
            self.plan_ui.open = false;
            self.plan_ui.unfolded.clear();
            cx.notify();
        }
        trim_contexts(
            &mut self.plan_ui.contexts,
            &mut self.plan_ui.used,
            self.active.as_deref(),
        );
    }
    pub(super) fn plan_measure(&self, part: u8, cx: &Context<Self>) -> AnyElement {
        let weak = cx.entity().downgrade();
        canvas(
            move |bounds, window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    let target = match part {
                        1 => &mut this.plan_ui.left,
                        2 => &mut this.plan_ui.right,
                        _ => &mut this.plan_ui.main,
                    };
                    if *target == bounds {
                        return;
                    }
                    *target = bounds;
                    let ui = &mut this.plan_ui;
                    let zoom = crate::size_ui::zoom(window);
                    ui.zoom = zoom;
                    let middle = ui.main.origin.x + ui.main.size.width / 2.;
                    let left = ui.left.right();
                    let right = ui.right.left();
                    let room =
                        (2. * f32::from((middle - left).min(right - middle)) / zoom - 24.).floor();
                    ui.room = room.max(30.);
                    ui.fit = ui.fit.wrapping_add(1);
                    let seq = ui.fit;
                    if ui.tight.is_none() {
                        ui.tight = Some(room < 150.);
                        ui.crowded = room < 30.;
                        cx.notify();
                        return;
                    }
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(160))
                            .await;
                        let _ = this.update(cx, |this, cx| {
                            if this.plan_ui.fit != seq {
                                return;
                            }
                            this.plan_ui.tight = Some(if this.plan_ui.tight == Some(true) {
                                room < 162.
                            } else {
                                room < 150.
                            });
                            this.plan_ui.crowded = room < 30.;
                            cx.notify();
                        });
                    })
                    .detach();
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }
    fn proof_seen(&self, step: &Value) -> String {
        let language =
            scoria::localization::Localizer::new(&self.prefs.language).unwrap_or_else(|_| {
                scoria::localization::Localizer::new("en").expect("English dictionary")
            });
        plan::proof_seen(step, |key, params| language.format(key, params))
    }
    pub(super) fn plan_island(&self, cx: &Context<Self>) -> AnyElement {
        let Some(view) = self.plan_current_view() else {
            return div().into_any_element();
        };
        if self.plan_ui.crowded {
            return div().into_any_element();
        }
        let plan = &view["plan"];
        let tally = scoria::plan::tally(plan);
        let done = tally["done"].as_u64().unwrap_or(0);
        let total = tally["total"].as_u64().unwrap_or(0);
        let finished = view["finished"] == true;
        let owner = self.plan_owner().unwrap();
        let opened = self.plan_ui.open;
        let label = if view["waiting"] == true {
            self.t("plan.waiting")
        } else if finished {
            self.t("plan.done")
        } else {
            scoria::plan::current(plan)["text"]
                .as_str()
                .unwrap_or_default()
                .into()
        };
        let toggle_owner = owner.clone();
        let button = div()
            .id("plan-cap")
            .track_focus(&self.plan_ui.focus)
            .focusable()
            .tab_stop(true)
            .role(Role::Button)
            .aria_label(format!("{}: {label}", self.t("plan.label")))
            .cursor_pointer()
            .h(design(30.))
            .pl(design(7.))
            .pr(design(if self.plan_ui.tight == Some(true) {
                7.
            } else {
                15.
            }))
            .flex()
            .items_center()
            .gap(design(9.))
            .child(ring(total, done, false, finished))
            .when(self.plan_ui.tight != Some(true), |d| {
                d.child(
                    div()
                        .truncate()
                        .text_size(design(13.5))
                        .font_weight(FontWeight::MEDIUM)
                        .child(label),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_plan(&toggle_owner, window, cx);
            }));
        let mut island = div()
            .id("plan-island")
            .occlude()
            .overflow_hidden()
            .rounded(design(if opened { 26. } else { 15. }))
            .bg(rgb(0))
            .text_color(rgb(0xffffff))
            .max_w(design(if opened { 440. } else { self.plan_ui.room }))
            .shadow(vec![
                BoxShadow {
                    inset: false,
                    color: rgba(0xffffff14).into(),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(0.5 * self.plan_ui.zoom),
                },
                BoxShadow {
                    inset: false,
                    color: rgba(0x00000047).into(),
                    offset: point(px(0.), px(6. * self.plan_ui.zoom)),
                    blur_radius: px(18. * self.plan_ui.zoom),
                    spread_radius: px(0.),
                },
            ]);
        if view["waiting"] == true {
            let glow = div()
                .absolute()
                .inset_0()
                .rounded(design(if opened { 26. } else { 15. }))
                .shadow(vec![
                    BoxShadow {
                        inset: true,
                        color: rgba(0xffffff8c).into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(1.5 * self.plan_ui.zoom),
                    },
                    BoxShadow {
                        inset: true,
                        color: rgba(0xffffff29).into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(10. * self.plan_ui.zoom),
                        spread_radius: px(0.),
                    },
                ]);
            island = island.child(if cx.reduce_motion() {
                glow.into_any_element()
            } else {
                glow.with_animation(
                    "plan-breathe",
                    Animation::new(Duration::from_millis(2800)).repeat_synced(),
                    |d, delta| d.opacity(0.725 + 0.275 * (std::f32::consts::TAU * delta).cos()),
                )
                .into_any_element()
            });
        }
        if !opened {
            island = island.child(button);
        } else {
            let close_owner = owner.clone();
            let count = self
                .t("plan.count")
                .replace("{done}", &done.to_string())
                .replace("{total}", &total.to_string());
            let mut sheet = div()
                .w(design(440.))
                .max_w_full()
                .px(design(16.))
                .pt(design(8.))
                .pb(design(14.))
                .child(
                    div()
                        .id("plan-head")
                        .track_focus(&self.plan_ui.head_focus)
                        .rounded(design(12.))
                        .focus_visible(|d| d.bg(rgba(0xffffff1a)))
                        .h(design(36.))
                        .mb(design(4.))
                        .flex()
                        .items_center()
                        .gap(design(10.))
                        .text_size(design(13.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgba(0xffffff9e))
                        .role(Role::Button)
                        .focusable()
                        .tab_stop(true)
                        .cursor_pointer()
                        .child(ring(total, done, true, finished))
                        .child(count)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if this.plan_click_valid(&close_owner) {
                                this.close_plan(window, cx);
                            }
                        })),
                );
            if view["waiting"] == true
                && let Some(wait) = plan["wait"].as_str().filter(|s| !s.is_empty())
            {
                sheet = sheet.child(
                    div()
                        .ml(design(32.))
                        .mb(design(8.))
                        .text_size(design(13.))
                        .line_height(design(18.))
                        .child(wait.to_owned()),
                );
            }
            let current = plan["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .position(|s| s["state"] == "open");
            let mut rows = div().id("plan-steps").overflow_y_scroll().max_h(design(
                (f32::from(self.plan_ui.main.size.height) / self.plan_ui.zoom - 220.).max(100.),
            ));
            for (i, step) in plan["steps"].as_array().into_iter().flatten().enumerate() {
                let state = step["state"].as_str().unwrap_or("open");
                let by = step["by"].as_str().unwrap_or_default();
                let key = format!("{i}:{}", step["text"].as_str().unwrap_or_default());
                let under = if state == "done" {
                    step["proof"].as_str()
                } else if state == "dropped" {
                    step["reason"].as_str()
                } else {
                    None
                };
                let unfolded = self.plan_ui.unfolded.contains(&key);
                let mut words = div()
                    .flex_1()
                    .min_w_0()
                    .text_size(design(13.5))
                    .line_height(design(18.))
                    .font_weight(if current == Some(i) {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .text_color(if current == Some(i) {
                        rgba(0xffffffff)
                    } else if state == "done" {
                        rgba(0xffffff9e)
                    } else if state == "dropped" {
                        rgba(0xffffff66)
                    } else {
                        rgba(0xffffff80)
                    })
                    .child(
                        div()
                            .when(state == "dropped", |d| d.line_through())
                            .child(step["text"].as_str().unwrap_or_default().to_owned()),
                    );
                if let Some(under) = under.filter(|s| !s.is_empty()) {
                    words = words.child(
                        div()
                            .mt(design(2.))
                            .text_size(design(12.))
                            .line_height(design(16.))
                            .text_color(rgba(if unfolded { 0xffffff8c } else { 0xffffff66 }))
                            .when(!unfolded, |d| d.line_clamp(2).text_ellipsis())
                            .child(under.to_owned()),
                    );
                }
                let seen = if state == "done" {
                    self.proof_seen(step)
                } else {
                    String::new()
                };
                if !seen.is_empty() {
                    words = words.child(
                        div()
                            .mt(design(3.))
                            .truncate()
                            .text_size(design(11.5))
                            .line_height(design(15.))
                            .text_color(if by == "check" {
                                rgba(0x30d158cc)
                            } else {
                                rgba(0xffffff57)
                            })
                            .child(seen),
                    );
                }
                let row_owner = owner.clone();
                rows = rows.child(
                    div()
                        .id(("plan-step", i))
                        .role(Role::Button)
                        .focusable()
                        .tab_stop(under.is_some())
                        .cursor_pointer()
                        .rounded(design(10.))
                        .py(design(5.))
                        .flex()
                        .gap(design(11.))
                        .child(div().mt(design(1.)).child(mark(
                            if state == "open" && current == Some(i) {
                                "now"
                            } else {
                                state
                            },
                            by,
                        )))
                        .child(words)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.fold_plan(&row_owner, &key, cx);
                        })),
                );
            }
            island = island.child(sheet.child(rows));
            let outside_owner = owner;
            island = island.on_mouse_down_out(cx.listener(move |this, _, _, cx| {
                if this.plan_click_valid(&outside_owner) {
                    this.plan_ui.open = false;
                    cx.notify();
                }
            }));
        }
        div()
            .absolute()
            .top(design(3.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .px(design(16.))
            .child(island)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    #[core::prelude::v1::test]
    fn source_two_idle_context_limit_preserves_active_and_owned_worker_then_releases() {
        let mut contexts = (0..6)
            .map(|n| (n.to_string(), PlanContext::default()))
            .collect::<BTreeMap<_, _>>();
        let mut used = (0..6).map(|n| n.to_string()).collect::<VecDeque<_>>();
        let worker = contexts["0"].clone();
        trim_contexts(&mut contexts, &mut used, Some("1"));
        assert_eq!(
            contexts.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["0", "1", "4", "5"]
        );
        drop(worker);
        trim_contexts(&mut contexts, &mut used, Some("1"));
        assert_eq!(
            contexts.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["1", "4", "5"]
        );
        trim_contexts(&mut contexts, &mut used, None);
        assert_eq!(
            contexts.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["4", "5"]
        );
    }
    #[core::prelude::v1::test]
    fn document_judge_owns_provider_worker_outside_gate_runtime_and_matches_source_wire() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let config = providers::ProviderConfig {
            id: "custom".into(),
            name: "Owned proof judge".into(),
            model: "owned-proof-model".into(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            ..Default::default()
        };
        let peer = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        assert!(std::time::Instant::now() < deadline);
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(error) => panic!("{error}"),
                }
            };
            socket
                .set_read_timeout(Some(Duration::from_secs(4)))
                .unwrap();
            let mut bytes = vec![];
            let mut buffer = [0; 4096];
            let body = loop {
                let n = socket.read(&mut buffer).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(at) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                    let length = String::from_utf8_lossy(&bytes[..at])
                        .lines()
                        .find_map(|line| {
                            line.split_once(':')
                                .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                                .map(|(_, value)| value.trim().parse::<usize>().unwrap())
                        })
                        .unwrap();
                    if bytes.len() >= at + 4 + length {
                        break serde_json::from_slice::<Value>(&bytes[at + 4..at + 4 + length])
                            .unwrap();
                    }
                }
            };
            let reply=json!({"choices":[{"message":{"content":"{\"unmet\":[]}"},"finish_reason":"stop"}],"usage":{"total_tokens":2}}).to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",reply.len(),reply).unwrap();
            body
        });
        let docs = json!([{"shown":"owned.md","facts":{"kind":"text","text":"Owned document result","lines":1,"chars":21}}]);
        let options = providers::CompletionOptions {
            tools: vec![plan::schema()],
            max_tokens: Some(9999),
            output_limit: Some(1000),
            ..Default::default()
        };
        let callback = judge(config, options, "Original user request".into());
        let future = callback(
            docs.clone(),
            scoria::proof_io::Control {
                cancel: Arc::new(AtomicBool::new(false)),
                deadline: std::time::Instant::now() + Duration::from_secs(4),
            },
        );
        // This reproduces the real gate executor. A direct synchronous provider
        // call here would panic when its transport attempts a nested block_on.
        let result = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
            .unwrap();
        assert_eq!(result, json!({"unmet":[]}));
        let wire = peer.join().unwrap();
        assert_eq!(wire["model"], "owned-proof-model");
        assert_eq!(wire["max_tokens"], 400);
        assert!(wire.get("tools").is_none());
        assert_eq!(
            wire["messages"],
            json!(scoria::plan::proof::judge_messages(
                &json!("Original user request"),
                docs.as_array().unwrap()
            ))
        );
    }
}
