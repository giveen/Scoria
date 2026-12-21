use super::*;

struct Changing(Arc<AtomicBool>);
impl Drop for Changing {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Scoria {
    pub(super) fn clear_locked_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.revoke_permission_grants();
        self.pending_fork = None;
        self.retain_workspace_record();
        self.invalidate_photo_media(window, cx);
        self.cancel_message_edit(window, cx);
        self.password_first = None;
        self.password_step = 1;
        if let Some(id) = self.active.clone() {
            // Sealed helper records stay on disk for the next unlock; only the
            // live runtime binding is revoked here.
            self.forget_helpers(&id);
        }
        if let Some(id) = self.active.take() {
            self.revoke_plan_context(&id);
            self.unlocked.remove(&id);
        }
        self.conversation = Conversation::default();
        self.notes = notes_panel::NotesUi::default();
        self.clear_attachments();
        self.composer
            .update(cx, |input, cx| input.clear(window, cx));
        for key in ["notes", "password", "confirm-password"] {
            self.inputs[key].update(cx, |input, cx| input.clear(window, cx));
        }
        self.browser.reset(uuid::Uuid::new_v4().to_string());
        self.view = self.workspace_mode.state.mode.view().into();
        self.overlay = None;
        self.password_target = None;
    }
    fn password_change_ready(&mut self, cx: &App) -> bool {
        if self.read_only
            || self.busy
            || self.split.as_ref().is_some_and(|pane| pane.read(cx).busy)
            || self
                .routines
                .busy
                .lock()
                .map(|busy| !busy.is_empty())
                .unwrap_or(true)
        {
            self.status = "End running replies and routines before changing a password.".into();
            return false;
        }
        true
    }
    pub(super) fn password_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.password_change_ready(cx) {
            return;
        }
        let Some(id) = self.active.clone() else {
            self.status = "Open a saved chat first.".into();
            return;
        };
        let Some(chat) = self
            .library
            .chats
            .iter()
            .find(|chat| chat.id == id && !chat.temporary)
        else {
            self.status = "Temporary chats cannot have passwords.".into();
            return;
        };
        let locked = chat.extra.contains_key("lock");
        if locked && !self.unlocked.contains_key(&id) {
            self.status = "Unlock this chat before changing its password.".into();
            return;
        }
        self.password_target = Some(id);
        self.password_remove_confirm = false;
        self.password_first = None;
        self.password_step = 1;
        for key in ["password", "confirm-password"] {
            self.inputs[key].update(cx, |input, cx| input.clear(window, cx));
        }
        self.status.clear();
        self.overlay = Some(if locked { "protection" } else { "protect" }.into());
        if !locked {
            window.focus(&self.inputs["password"].read(cx).focus_handle(cx), cx);
        }
        cx.notify();
    }

    pub(super) fn change_password(
        &mut self,
        removing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.password_change_ready(cx) {
            return;
        }
        let Some(id) = self
            .active
            .clone()
            .filter(|id| Some(id) == self.password_target.as_ref())
        else {
            self.status = "The selected chat changed. Open its password settings again.".into();
            return;
        };
        if removing && !self.password_remove_confirm {
            self.password_remove_confirm = true;
            cx.notify();
            return;
        }
        let existing = self.unlocked.get(&id).map(|(key, _)| key.clone());
        if removing && existing.is_none() {
            self.status = "Unlock this chat before removing its password.".into();
            return;
        }
        let password = if removing {
            zeroize::Zeroizing::new(String::new())
        } else if self.password_step == 1 {
            let password = zeroize::Zeroizing::new(self.input_text("password", cx));
            if password.is_empty() {
                self.status = "Enter a password.".into();
                return;
            }
            self.password_first = Some(password);
            self.password_step = 2;
            self.status.clear();
            self.inputs["password"].update(cx, |input, cx| input.clear(window, cx));
            self.inputs["confirm-password"].update(cx, |input, cx| input.clear(window, cx));
            window.focus(
                &self.inputs["confirm-password"].read(cx).focus_handle(cx),
                cx,
            );
            cx.notify();
            return;
        } else {
            let confirmation = zeroize::Zeroizing::new(self.input_text("confirm-password", cx));
            let Some(password) = self.password_first.take() else {
                self.password_step = 1;
                return;
            };
            if password.as_str() != confirmation.as_str() {
                self.password_step = 1;
                self.status = self.t("lock.mismatch");
                self.inputs["confirm-password"].update(cx, |input, cx| input.clear(window, cx));
                window.focus(&self.inputs["password"].read(cx).focus_handle(cx), cx);
                cx.notify();
                return;
            }
            password
        };
        // Flush the latest helper snapshot so protect() seals it with the chat.
        self.sync_helpers(cx);
        self.persist();
        let loaded = match serde_json::to_value(&self.conversation) {
            Ok(value) => value,
            Err(error) => {
                self.status = error.to_string();
                return;
            }
        };
        if self
            .protection_changing
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        self.busy = true;
        self.status.clear();
        self.overlay = Some("password-changing".into());
        for key in ["password", "confirm-password"] {
            self.inputs[key].update(cx, |input, cx| input.clear(window, cx));
        }
        self.invalidate_photo_media(window, cx);
        let changing = self.protection_changing.clone();
        let store = self.store.clone();
        let target = id.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _changing = Changing(changing);
            let result = if removing {
                scoria::protection::unprotect(
                    &store,
                    &target,
                    existing.as_ref().unwrap(),
                    Some(&loaded),
                )
                .map(|_| None)
            } else {
                scoria::protection::protect(&store, &target, password.as_str(), Some(&loaded))
                    .map(Some)
            }
            .map_err(|error| error.to_string());
            let _ = tx.send(result);
        });
        cx.spawn_in(window,async move|this,cx|{
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                let result=match rx.try_recv(){Ok(result)=>result,Err(mpsc::TryRecvError::Empty)=>continue,Err(mpsc::TryRecvError::Disconnected)=>Err("Password worker ended unexpectedly. Reopen the chat with its password if protection was applied.".into())};
                let _=cx.update(|window,cx|this.update(cx,|this,cx|{
                    this.busy=false;this.overlay=None;this.password_target=None;this.password_remove_confirm=false;
                    match Library::load(&this.store){
                        Ok(library)=>this.library=library,
                        Err(error)=>{this.status=error.to_string();this.read_only=true;this.conversation=Conversation::default();this.active=None;cx.notify();return;}
                    }
                    match result {
                        Ok(Some(protected))=>{
                            drop(protected);
                            this.clear_locked_chat(window,cx);
                            this.password_target=Some(id.clone());this.overlay=Some("unlock".into());this.status.clear();
                            window.focus(&this.inputs["password"].read(cx).focus_handle(cx),cx);
                        }
                        Ok(None)=>{this.unlocked.remove(&id);this.status.clear();}
                        Err(error)=>{
                            this.status=error;
                            if this.library.chats.iter().any(|chat|chat.id==id && chat.extra.contains_key("lock")) && !this.unlocked.contains_key(&id){
                                this.active=None;this.conversation=Conversation::default();this.clear_attachments();this.composer.update(cx,|input,cx|input.clear(window,cx));
                            }
                        }
                    }
                    this.notes=notes_panel::NotesUi::default();
                    for key in ["notes","password","confirm-password"]{this.inputs[key].update(cx,|input,cx|input.clear(window,cx));}
                    this.last_revision=this.store.revision();cx.notify();
                }));
                break;
            }
        }).detach();
        cx.notify();
    }

    pub(super) fn protection_view(&self, mode: &str, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let mut body = vec![self.label(if mode == "protect" {
            self.t(if self.password_step == 2 {
                "lock.repeat"
            } else {
                "lock.set.title"
            })
        } else if mode == "password-changing" {
            if self.password_remove_confirm {
                format!("{}…", self.t("lock.remove"))
            } else {
                self.t("lock.set.busy")
            }
        } else {
            self.t("lock.guard.title")
        })];
        if mode == "protect" {
            body.push(self.hint(self.t(if self.password_step == 2 {
                "lock.set.again"
            } else {
                "lock.set.text"
            })));
            body.push(self.field(
                if self.password_step == 2 {
                    "confirm-password"
                } else {
                    "password"
                },
                44.,
            ));
            body.push(self.hint(self.t("lock.set.note")));
            body.push(
                div()
                    .flex()
                    .justify_end()
                    .child(self.button(
                        "cancel-password",
                        self.t("settings.mcp.cancel"),
                        Command::Close,
                        cx,
                    ))
                    .child(self.button(
                        "set-password",
                        self.t(if self.password_step == 2 {
                            "lock.set.ok"
                        } else {
                            "lock.next"
                        }),
                        Command::SetPassword,
                        cx,
                    ))
                    .into_any_element(),
            );
        } else if mode == "protection" {
            body.push(self.hint(self.t("lock.guard.text")));
            body.push(self.button("relock-chat", self.t("lock.now"), Command::Relock, cx));
            body.push(self.button(
                "remove-password",
                self.t(if self.password_remove_confirm {
                    "lock.remove.confirm"
                } else {
                    "lock.remove"
                }),
                Command::RemovePassword,
                cx,
            ));
            body.push(self.button(
                "cancel-password",
                self.t("settings.mcp.cancel"),
                Command::Close,
                cx,
            ));
        }
        if !self.status.is_empty() {
            body.push(self.hint(self.status.clone()));
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x00000094))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(design(480.))
                    .max_w(relative(0.94))
                    .p(design(24.))
                    .rounded(design(24.))
                    .bg(rgb(p.surface))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .flex()
                    .flex_col()
                    .gap(design(14.))
                    .children(body),
            )
            .into_any_element()
    }
}
