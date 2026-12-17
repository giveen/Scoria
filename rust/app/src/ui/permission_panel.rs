use super::*;
use scoria::permissions::{self, Mode, ModeHandle};

pub(super) struct PendingApproval {
    pub id: uuid::Uuid,
    pub name: String,
    pub arguments: Value,
    pub cwd: PathBuf,
    pub annotations: Option<Value>,
    pub about: Box<Value>,
    pub grants: Option<scoria::permissions::store::Grants>,
    pub saving: bool,
    pub save_cancel: Arc<AtomicBool>,
    pub always_rule: Option<scoria::permissions::approval::Rule>,
    pub reply: mpsc::Sender<bool>,
    pub owner: Arc<AtomicBool>,
    pub mode: ModeHandle,
}
impl PendingApproval {
    fn active(&self) -> bool {
        !self.owner.load(Ordering::Acquire)
    }
    fn quiet(&self, mode: Mode) -> bool {
        if self.about.get("rule").is_some() {
            return false;
        }
        !permissions::needs_approval(
            permissions::Platform::native(),
            mode,
            permissions::native_name(&self.name),
            &self.arguments,
            &self.cwd.to_string_lossy(),
            self.annotations.as_ref(),
        )
    }
}
fn settle(pending: &mut Option<PendingApproval>, id: Option<uuid::Uuid>, allow: bool) {
    if id.is_some_and(|id| pending.as_ref().is_none_or(|pending| pending.id != id)) {
        return;
    }
    if let Some(pending) = pending.take() {
        if !allow {
            pending.save_cancel.store(true, Ordering::Release);
        }
        let allow = allow && pending.active();
        let _ = pending.reply.send(allow);
    }
}
fn resolve_mode(pending: &mut Option<PendingApproval>, mode: &ModeHandle) {
    if pending.as_ref().is_some_and(|pending| {
        pending.active() && pending.mode.same_owner(mode) && pending.quiet(mode.get())
    }) {
        settle(pending, None, true);
    }
}
impl Scoria {
    pub(super) fn approval_title(&self, name: &str, args: &Value, about: &Value) -> String {
        let title = about["title"].as_str().unwrap_or(name);
        let has_purpose = matches!(
            name,
            "run_bash" | "run_zsh" | "run_powershell" | "write_file" | "edit_file"
        ) && scoria::permissions::approval::purpose(args).is_some();
        if has_purpose || name.starts_with("mcp__") {
            title.into()
        } else {
            self.t(title)
        }
    }
    pub(super) fn sync_permission_mode(&mut self) {
        let mode = Mode::saved(&self.pane_mode);
        if self.permission_owner != self.active {
            self.revoke_permission_grants();
            self.permission_mode = ModeHandle::new(mode);
            self.permission_owner = self.active.clone();
        } else {
            self.permission_mode.set(mode);
        }
    }
    pub(super) fn answer_approval(&mut self, id: Option<uuid::Uuid>, allow: bool) {
        let readonly_owner = self.read_only
            && self
                .pending_approval
                .as_ref()
                .is_some_and(|pending| pending.mode.same_owner(&self.permission_mode));
        settle(&mut self.pending_approval, id, allow && !readonly_owner);
    }
    pub(super) fn resolve_mode_approval(&mut self) {
        if self.read_only {
            return;
        }
        resolve_mode(&mut self.pending_approval, &self.permission_mode);
    }
    pub(super) fn revoke_permission_grants(&mut self) {
        if let Some(grants) = self.permission_grants.take() {
            grants.revoke();
        }
    }
    pub(super) fn refresh_permission_grants(&mut self) {
        self.revoke_permission_grants();
        self.permission_grants = self.active.as_ref().map(|id| {
            scoria::permissions::store::Grants::new(
                self.store.clone(),
                id.clone(),
                self.unlocked.get(id).map(|(key, _)| key.clone()),
            )
        });
    }
    pub(super) fn toggle_approval_details(&mut self, id: uuid::Uuid) {
        if self.pending_approval.as_ref().is_none_or(|p| p.id != id) {
            return;
        }
        let open = !self.approval_details;
        match self.store.write("native-approval-details", &json!(open)) {
            Ok(()) => self.approval_details = open,
            Err(error) => {
                self.approval_details = open;
                self.status = format!("Approval details preference could not be saved: {error}");
            }
        }
    }
    pub(super) fn remember_approval(&mut self, id: uuid::Uuid, cx: &mut Context<Self>) {
        let Some(pending) = self
            .pending_approval
            .as_mut()
            .filter(|p| p.id == id && !p.saving && p.active())
        else {
            return;
        };
        if self.read_only && pending.mode.same_owner(&self.permission_mode) {
            return;
        }
        if pending.about.get("rule").is_some() {
            return;
        }
        let Some(rule) = pending.always_rule.clone() else {
            return;
        };
        let Some(grants) = pending.grants.clone() else {
            return;
        };
        pending.saving = true;
        self.approval_error = None;
        let cancel = pending.owner.clone();
        let save_cancel = pending.save_cancel.clone();
        let task = cx.background_executor().spawn(async move {
            grants.allow_unless(&rule.key, || {
                cancel.load(Ordering::Acquire) || save_cancel.load(Ordering::Acquire)
            })
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                let Some(pending) = this.pending_approval.as_mut().filter(|p| p.id == id) else {
                    return;
                };
                pending.saving = false;
                match result {
                    Ok(()) => this.answer_approval(Some(id), true),
                    Err(_) => this.approval_error = Some(this.t("approve.saveFailed")),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn reset_permissions(&mut self) {
        if self.read_only || self.pane_mode != "ask" || self.plain_chat() {
            return;
        }
        let Some(id) = self.active.clone() else {
            return;
        };
        let key = self.unlocked.get(&id).map(|(key, _)| key.clone());
        let grants = scoria::permissions::store::Grants::new(self.store.clone(), id, key);
        match grants.reset() {
            Ok(()) => {
                self.status.clear();
                self.overlay = None;
            }
            Err(error) => self.status = error.to_string(),
        }
    }
    pub(super) fn can_reset_permissions(&self) -> bool {
        !self.read_only
            && !self.plain_chat()
            && self.pane_mode == "ask"
            && self.active.as_ref().is_some_and(|id| {
                let protected = self
                    .library
                    .chats
                    .iter()
                    .any(|chat| &chat.id == id && chat.extra.contains_key("lock"));
                if protected && !self.unlocked.contains_key(id) {
                    return false;
                }
                scoria::permissions::store::Grants::new(
                    self.store.clone(),
                    id.clone(),
                    self.unlocked.get(id).map(|(key, _)| key.clone()),
                )
                .rules()
                .is_ok_and(|rules| !rules.is_empty())
            })
    }
    fn approval_button(
        &self,
        id: &str,
        label: String,
        command: Command,
        disabled: bool,
        accent: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.chat_palette();
        let reveal = id == "approval-details";
        div()
            .id(SharedString::from(id.to_owned()))
            .focusable()
            .tab_stop(!disabled)
            .role(Role::Button)
            .aria_label(label.clone())
            .h(design(30.))
            .px(design(16.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(design(13.5))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(if reveal {
                rgba(0)
            } else if accent {
                rgb(p.accent)
            } else {
                rgba((p.text << 8) | 18)
            })
            .text_color(rgb(if reveal {
                p.muted
            } else if accent {
                p.on_accent
            } else {
                p.text
            }))
            .when(disabled, |s| s.opacity(0.5))
            .when(!disabled, |s| {
                s.cursor_pointer()
                    .hover(move |s| {
                        s.bg(if accent {
                            rgb(p.accent)
                        } else {
                            rgba((p.text << 8) | 28)
                        })
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.command(command.clone(), window, cx)
                    }))
            })
            .child(label)
            .into_any_element()
    }
    pub(super) fn approval_view(&self, cx: &Context<Self>) -> AnyElement {
        let Some(pending) = self.pending_approval.as_ref() else {
            return div().into_any_element();
        };
        let p = self.chat_palette();
        let about = &pending.about;
        let id = pending.id;
        let effect = about["effect"].as_str().unwrap_or("run");
        let light = p.background == 0xf0f3f8;
        let basalt = self.palette().accent == 0xff7a3d;
        let tone = if basalt {
            match effect {
                "read" => 0xa3b84b,
                "change" | "install" => 0xe9c341,
                "delete" | "system" => 0xd93a5b,
                "online" => 0x6e9cc9,
                _ => p.text,
            }
        } else {
            match (effect, light) {
                ("read", false) => 0x6ecd8c,
                ("read", true) => 0x168a46,
                ("change" | "install", false) => 0xffb460,
                ("change" | "install", true) => 0xc86e00,
                ("delete" | "system", false) => 0xff7369,
                ("delete" | "system", true) => 0xd63028,
                ("online", false) => 0x8cbeff,
                ("online", true) => 0x166ad6,
                _ => p.text,
            }
        };
        let icon = if about["kind"] == "file" {
            "file"
        } else if about["kind"] == "web" {
            "globe"
        } else {
            "terminal"
        };
        let mut chips = Vec::new();
        if let Some(rule) = about
            .get("rule")
            .filter(|rule| scoria::localization::js_truthy(rule))
        {
            chips.push(
                div()
                    .h(design(24.))
                    .px(design(10.))
                    .rounded_full()
                    .bg(rgba((p.text << 8) | 18))
                    .text_color(rgb(p.muted))
                    .text_size(design(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .gap(design(6.))
                    .child(
                        svg()
                            .path("message-rule.svg")
                            .size(design(13.))
                            .text_color(rgb(p.muted)),
                    )
                    .child(
                        self.t("approve.rule")
                            .replace("{name}", &scoria::rules::editor::display(rule)),
                    )
                    .into_any_element(),
            );
        }
        if about["badge"] == true {
            chips.push(
                div()
                    .h(design(24.))
                    .px(design(10.))
                    .rounded_full()
                    .bg(rgba((tone << 8) | 24))
                    .text_color(rgb(tone))
                    .text_size(design(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .gap(design(6.))
                    .child(div().size(design(5.)).rounded_full().bg(rgb(tone)))
                    .child(self.t(&format!("approve.effect.{effect}")))
                    .into_any_element(),
            );
        }
        let places = about["places"].as_array().cloned().unwrap_or_default();
        for (at, place) in places.iter().take(3).enumerate() {
            let icon = if place["kind"] == "file" {
                "file"
            } else if place["kind"] == "site" {
                "globe"
            } else {
                "folder"
            };
            chips.push(
                div()
                    .id(SharedString::from(format!("approval-place-{at}")))
                    .aria_label(place["title"].as_str().unwrap_or("").to_owned())
                    .h(design(24.))
                    .max_w(design(220.))
                    .px(design(10.))
                    .rounded_full()
                    .bg(rgba((p.text << 8) | 12))
                    .text_color(rgb(p.muted))
                    .text_size(design(12.))
                    .flex()
                    .items_center()
                    .gap(design(6.))
                    .child(
                        svg()
                            .path(SharedString::from(format!("approval-{icon}.svg")))
                            .size(design(12.))
                            .text_color(rgb(p.muted)),
                    )
                    .child(
                        div()
                            .truncate()
                            .child(self.t(place["label"].as_str().unwrap_or(""))),
                    )
                    .into_any_element(),
            );
        }
        if places.len() > 3 {
            chips.push(
                div()
                    .text_size(design(12.))
                    .text_color(rgb(p.muted))
                    .child(format!("+{}", places.len() - 3))
                    .into_any_element(),
            );
        }
        let reveal = about["reveal"].as_str().unwrap_or("");
        let code = about["code"].as_str().unwrap_or("");
        let removed = about["removed"].as_str().unwrap_or("");
        let added = about["added"].as_str().unwrap_or("");
        let has_details = !code.is_empty() || !removed.is_empty() || !added.is_empty();
        let disabled = pending.saving
            || !pending.active()
            || (self.read_only && pending.mode.same_owner(&self.permission_mode));
        let mut footer = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(design(8.))
            .mt(design(14.));
        if has_details && !reveal.is_empty() {
            footer = footer.child(div().flex_1().flex().items_center().child(
                self.approval_button(
                    "approval-details",
                    format!(
                        "{} {}",
                        self.t(&format!(
                            "approve.{}.{reveal}",
                            if self.approval_details {
                                "hide"
                            } else {
                                "show"
                            }
                        )),
                        if self.approval_details { "⌃" } else { "⌄" }
                    ),
                    Command::ApprovalDetails(id),
                    pending.saving,
                    false,
                    cx,
                ),
            ));
        }
        footer = footer.child(self.approval_button(
            "decline-action",
            self.t("approve.deny"),
            Command::Approval(id, false),
            disabled,
            false,
            cx,
        ));
        if pending.always_rule.is_some() && pending.grants.is_some() {
            footer = footer.child(self.approval_button(
                "always-action",
                self.t(if pending.saving {
                    "approve.saving"
                } else {
                    "approve.always"
                }),
                Command::ApprovalAlways(id),
                disabled,
                false,
                cx,
            ));
        }
        footer = footer.child(self.approval_button(
            "approve-action",
            self.t("approve.allow"),
            Command::Approval(id, true),
            disabled,
            true,
            cx,
        ));
        let mut card = div()
            .id("approval-card")
            .w_full()
            .p(design(16.))
            .pb(design(12.))
            .rounded(design(24.))
            .bg(rgb(p.raised))
            .border(design(1.))
            .border_color(rgb(p.border))
            .text_size(design(14.))
            .text_color(rgb(p.text))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(design(12.))
                    .child(
                        div()
                            .size(design(32.))
                            .flex_shrink_0()
                            .rounded(design(10.))
                            .bg(rgba((tone << 8) | 31))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(SharedString::from(format!("approval-{icon}.svg")))
                                    .size(design(17.))
                                    .text_color(rgb(tone)),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(design(0.))
                            .pt(design(5.))
                            .flex()
                            .flex_col()
                            .gap(design(8.))
                            .child(
                                div()
                                    .text_size(design(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(design(22.))
                                    .child(self.approval_title(
                                        &pending.name,
                                        &pending.arguments,
                                        about,
                                    )),
                            )
                            .child(div().flex().flex_wrap().gap(design(6.)).children(chips)),
                    ),
            );
        if self.approval_details && has_details {
            let mut details = div()
                .id("approval-technical")
                .mt(design(12.))
                .max_h(design(if code.is_empty() { 232. } else { 184. }))
                .overflow_y_scroll()
                .py(design(if code.is_empty() { 6. } else { 9. }))
                .rounded(design(10.))
                .bg(if basalt {
                    rgba(0x080a0c5c)
                } else if light {
                    rgba(0x0000000a)
                } else {
                    rgba(0x00000047)
                })
                .font_family(if cfg!(windows) {
                    "Consolas"
                } else if cfg!(target_os = "macos") {
                    "Menlo"
                } else {
                    "DejaVu Sans Mono"
                })
                .font_weight(FontWeight::MEDIUM)
                .text_size(design(12.5))
                .line_height(design(19.));
            if !code.is_empty() {
                details = details.child(div().px(design(12.)).child(code.to_owned()));
            }
            let removed_color = if basalt {
                0xf492a5
            } else if light {
                0xb02820
            } else {
                0xffbcb5
            };
            let added_color = if basalt {
                0xbad46c
            } else if light {
                0x12783c
            } else {
                0xc0eece
            };
            let danger = if basalt {
                0xd93a5b
            } else if light {
                0xd63028
            } else {
                0xff7369
            };
            let success = if basalt {
                0xa3b84b
            } else if light {
                0x168a46
            } else {
                0x6ecd8c
            };
            for (text, sign, color, sign_color, background) in [
                (
                    removed,
                    "−",
                    removed_color,
                    danger,
                    rgba((danger << 8) | 23),
                ),
                (
                    added,
                    if removed.is_empty() { "" } else { "+" },
                    if removed.is_empty() {
                        p.text
                    } else {
                        added_color
                    },
                    success,
                    if removed.is_empty() {
                        rgba(0)
                    } else {
                        rgba((success << 8) | 23)
                    },
                ),
            ] {
                if text.is_empty() {
                    continue;
                }
                let text = text.replace("\r\n", "\n");
                let text = text.strip_suffix('\n').unwrap_or(&text);
                let lines = text.split('\n').collect::<Vec<_>>();
                for line in lines.iter().take(14) {
                    details = details.child(
                        div()
                            .w_full()
                            .flex()
                            .pl(design(if sign.is_empty() { 12. } else { 8. }))
                            .pr(design(12.))
                            .bg(background)
                            .text_color(rgb(color))
                            .when(!sign.is_empty(), |s| {
                                s.child(
                                    div()
                                        .w(design(16.))
                                        .flex_shrink_0()
                                        .text_color(rgb(sign_color))
                                        .child(sign),
                                )
                            })
                            .child(div().flex_1().min_w(design(0.)).child(if line.is_empty() {
                                " ".to_owned()
                            } else {
                                (*line).to_owned()
                            })),
                    );
                }
                if lines.len() > 14 {
                    details = details.child(
                        div()
                            .pt(design(3.))
                            .pl(design(24.))
                            .pr(design(12.))
                            .font_family("Inter")
                            .text_size(design(12.))
                            .text_color(rgb(p.muted))
                            .child(
                                self.t("approve.more")
                                    .replace("{count}", &(lines.len() - 14).to_string()),
                            ),
                    );
                }
            }
            card = card.child(details);
        }
        card = card.child(footer);
        if let Some(rule) = pending
            .always_rule
            .as_ref()
            .filter(|_| pending.grants.is_some())
        {
            card = card.child(
                div()
                    .mt(design(8.))
                    .text_size(design(12.))
                    .line_height(design(17.4))
                    .text_color(rgb(p.muted))
                    .child(self.t(&rule.hint)),
            );
        }
        if let Some(error) = &self.approval_error {
            card = card.child(
                div()
                    .mt(design(8.))
                    .text_size(design(12.))
                    .line_height(design(17.4))
                    .text_color(rgb(0xff7369))
                    .child(error.clone()),
            );
        }
        div()
            .w_full()
            .max_w(design(if self.prefs.width == "narrow" {
                680.
            } else {
                1320.
            }))
            .flex_shrink_0()
            .child(card)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(
        mode: &ModeHandle,
        command: &str,
    ) -> (Option<PendingApproval>, mpsc::Receiver<bool>) {
        let (tx, rx) = mpsc::channel();
        (
            Some(PendingApproval {
                id: uuid::Uuid::new_v4(),
                name: scoria::commands::shell_name().into(),
                arguments: json!({"command":command}),
                cwd: PathBuf::from(if cfg!(windows) {
                    r"C:\Project"
                } else {
                    "/project"
                }),
                annotations: None,
                about: Box::new(json!({})),
                grants: None,
                saving: false,
                save_cancel: Arc::new(AtomicBool::new(false)),
                always_rule: None,
                reply: tx,
                owner: Arc::new(AtomicBool::new(false)),
                mode: mode.clone(),
            }),
            rx,
        )
    }
    #[core::prelude::v1::test]
    fn rule_forced_requests_require_an_answer_after_permission_mode_changes() {
        for rule in [json!("Owned rule"), json!("")] {
            let mode = ModeHandle::new(Mode::Ask);
            let (mut pending, rx) = request(&mode, "echo safe");
            pending.as_mut().unwrap().about["rule"] = rule;
            for next in [Mode::Auto, Mode::Full] {
                mode.set(next);
                resolve_mode(&mut pending, &mode);
                assert!(pending.is_some());
                assert!(rx.try_recv().is_err());
            }
            settle(&mut pending, None, true);
            assert!(rx.recv().unwrap());
        }
    }
    #[core::prelude::v1::test]
    fn mode_settlement_clears_the_card_and_reply_together_only_when_allowed() {
        let mode = ModeHandle::new(Mode::Ask);
        let (mut pending, rx) = request(&mode, "echo safe");
        mode.set(Mode::Auto);
        resolve_mode(&mut pending, &mode);
        assert!(pending.is_none());
        assert!(rx.recv().unwrap());
        let (mut pending, rx) = request(&mode, "rm owned.txt");
        resolve_mode(&mut pending, &mode);
        assert!(pending.is_some());
        assert!(rx.try_recv().is_err());
        mode.set(Mode::Full);
        resolve_mode(&mut pending, &mode);
        assert!(pending.is_none());
        assert!(rx.recv().unwrap());
    }
    #[core::prelude::v1::test]
    fn stale_card_actions_cannot_answer_a_newer_request() {
        let mode = ModeHandle::default();
        let (mut pending, rx) = request(&mode, "echo safe");
        let id = pending.as_ref().unwrap().id;
        settle(&mut pending, Some(uuid::Uuid::new_v4()), true);
        assert!(pending.is_some());
        assert!(rx.try_recv().is_err());
        settle(&mut pending, Some(id), false);
        assert!(pending.is_none());
        assert!(!rx.recv().unwrap());
    }
    #[core::prelude::v1::test]
    fn forwarded_worker_requests_keep_their_own_mode_and_cancellation_owner() {
        let worker = ModeHandle::default();
        let main = ModeHandle::new(Mode::Full);
        let (mut pending, rx) = request(&worker, "echo safe");
        resolve_mode(&mut pending, &main);
        assert!(pending.is_some());
        assert!(rx.try_recv().is_err());
        settle(&mut pending, None, true);
        assert!(rx.recv().unwrap());
        let (mut pending, rx) = request(&worker, "echo safe");
        pending
            .as_ref()
            .unwrap()
            .owner
            .store(true, Ordering::Release);
        settle(&mut pending, None, true);
        assert!(!rx.recv().unwrap());
    }
}
