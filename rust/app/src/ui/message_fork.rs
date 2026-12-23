use super::*;
use scoria::chat_fork::{self, ForkRequest};

impl Scoria {
    pub(super) fn fork_marker(&self, at: usize, message: &Value, cx: &Context<Self>) -> AnyElement {
        let source = message["from"].as_str().unwrap_or_default();
        let title = self
            .library
            .chats
            .iter()
            .find(|chat| chat.id == source)
            .map(|chat| {
                self.unlocked
                    .get(source)
                    .map(|(_, title)| title.as_str())
                    .unwrap_or(&chat.title)
            })
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| message["title"].as_str().unwrap_or_default());
        let label = self.t("fork.from").replace("{name}", title);
        let source_id = source.to_owned();
        div()
            .flex()
            .justify_center()
            .child(
                div()
                    .id(SharedString::from(format!("fork-origin-{at}")))
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label(label.clone())
                    .flex()
                    .items_center()
                    .gap(design(6.))
                    .px(design(12.))
                    .h(design(30.))
                    .rounded(design(15.))
                    .cursor_pointer()
                    .text_size(design(13.))
                    .text_color(rgb(self.palette().muted))
                    .hover(|s| {
                        s.bg(rgb(self.palette().raised))
                            .text_color(rgb(self.palette().text))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.command(Command::Open(source_id.clone()), window, cx)
                    }))
                    .child(
                        svg()
                            .path("split.svg")
                            .size(design(13.))
                            .text_color(rgb(self.palette().muted)),
                    )
                    .child(label),
            )
            .into_any_element()
    }
    pub(super) fn restore_fork_prompt(&mut self, id: &str) {
        let key = self.unlocked.get(id).map(|(key, _)| key);
        match chat_fork::load_pending_prompt(&self.store, id, key) {
            Ok(Some(pending)) => {
                if self
                    .conversation
                    .messages
                    .iter()
                    .any(|entry| entry["role"] == "user" && entry["nativeForkPromptOwner"] == id)
                {
                    if let Err(error) =
                        chat_fork::acknowledge_prompt(&self.store, id, &pending, key)
                    {
                        self.status = format!(
                            "The fork question was already sent; saved draft cleanup failed: {error}"
                        );
                    } else {
                        self.clear_submitted_draft(id);
                    }
                } else {
                    self.pending_fork = Some((id.into(), pending.entry));
                }
            }
            Ok(None) => {}
            Err(error) => {
                self.pending_fork = Some((id.into(), Value::Null));
                self.status = format!("Could not restore the saved fork question: {error}");
            }
        }
    }
    pub(super) fn prepared_fork_prompt(&self, text: &str) -> anyhow::Result<Option<Value>> {
        let Some((owner, entry)) = &self.pending_fork else {
            return Ok(None);
        };
        anyhow::ensure!(
            self.active.as_ref() == Some(owner),
            "Fork question belongs to another conversation"
        );
        let mut entry = scoria::fork_prompt::prepare(
            entry,
            text,
            &self.attachments,
            !self.plain_chat() && self.pane_provider != "antigravity",
        )?;
        entry["nativeForkPromptOwner"] = json!(owner);
        Ok(Some(entry))
    }
    pub(super) fn finish_fork_prompt(&mut self, owner: &str) -> anyhow::Result<()> {
        let Some((expected_owner, expected)) = &self.pending_fork else {
            return Ok(());
        };
        anyhow::ensure!(expected_owner == owner, "Fork draft owner changed");
        let key = self.unlocked.get(owner).map(|(key, _)| key);
        let pending = chat_fork::load_pending_prompt(&self.store, owner, key)?
            .ok_or_else(|| anyhow::anyhow!("Fork draft disappeared before submission cleanup"))?;
        anyhow::ensure!(
            &pending.entry == expected,
            "Saved fork question changed before submission cleanup"
        );
        chat_fork::acknowledge_prompt(&self.store, owner, &pending, key)?;
        self.pending_fork = None;
        Ok(())
    }
    pub(super) fn remove_fork_image(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.message_changes_allowed() {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            self.save_workspace_draft(cx)?;
            let (owner, entry) = self
                .pending_fork
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("No fork question is open"))?;
            anyhow::ensure!(
                self.active.as_ref() == Some(owner),
                "Fork question owner changed"
            );
            let next = scoria::fork_prompt::remove_image(entry, at)?;
            let key = self.unlocked.get(owner).map(|(key, _)| key);
            chat_fork::update_pending_prompt(&self.store, owner, entry, &next, key)?;
            self.pending_fork = Some((owner.clone(), next));
            Ok(())
        })();
        match result {
            Ok(()) => self.invalidate_photo_media(window, cx),
            Err(error) => self.status = error.to_string(),
        }
    }
    pub(super) fn fork_photo_items(&self) -> Vec<scoria::photo::Item> {
        let Some((owner, entry)) = &self.pending_fork else {
            return Vec::new();
        };
        if self.active.as_ref() != Some(owner) {
            return Vec::new();
        }
        let urls = scoria::fork_prompt::image_urls(entry).unwrap_or_default();
        entry["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|item| item["image"] == true)
            .zip(urls)
            .map(|(item, url)| scoria::photo::Item {
                url,
                name: item["name"].as_str().unwrap_or("Saved image").into(),
                href: String::new(),
                width: item["width"].as_f64().unwrap_or(400.),
                height: item["height"].as_f64().unwrap_or(300.),
            })
            .collect()
    }
    pub(super) fn fork_prompt_preview(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (owner, entry) = self.pending_fork.as_ref()?;
        if self.active.as_ref() != Some(owner) {
            return None;
        }
        if entry.is_null() {
            return Some(div().child(self.hint("Saved fork question is unavailable; resolve its data error before sending.")).into_any_element());
        }
        let count = entry["attachments"].as_array().map_or(0, Vec::len);
        let images = self.fork_photo_items();
        let mut cards = Vec::new();
        for (at, item) in entry["attachments"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let name = item["name"].as_str().unwrap_or("Saved file");
            if item["image"] == true {
                let card = div().flex().items_center().gap(design(4.));
                cards.push(
                    card.child(self.button(
                        format!("remove-fork-image-{at}"),
                        format!("Remove {name}"),
                        Command::Message(message_actions::MessageAction::RemoveForkImage(at)),
                        cx,
                    ))
                    .into_any_element(),
                );
            } else {
                cards.push(div().child(self.hint(name)).into_any_element());
            }
        }
        Some(
            div()
                .child(self.hint(format!(
                    "Forked question · {count} saved attachments retained"
                )))
                .when(!images.is_empty(), |s| {
                    s.child(self.photo_gallery(images, "fork-prompt-images".into(), cx))
                })
                .child(div().flex().flex_wrap().gap(design(4.)).children(cards))
                .into_any_element(),
        )
    }
    pub(super) fn fork_message(
        &mut self,
        selected: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.forking
            || self.quick.is_quick
            || self.temporary_chat()
            || !self.message_changes_allowed()
        {
            return;
        }
        if self.active_message_edit_exists() {
            self.status = "Save or cancel the message edit before forking.".into();
            return;
        }
        if let Err(error) = self
            .save_workspace_draft(cx)
            .and_then(|()| self.persist_checked())
        {
            self.status = error.to_string();
            return;
        }
        let Some(source) = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
            .cloned()
        else {
            return;
        };
        let owner = source.id.clone();
        let lock = source.extra.get("lock").cloned();
        let key = self.unlocked.get(&owner).map(|(key, _)| key.clone());
        let title = self
            .unlocked
            .get(&owner)
            .map(|(_, title)| title.clone())
            .unwrap_or_else(|| source.title.clone());
        let store = self.store.clone();
        let profile = self.profile.clone();
        let conversation = self.conversation.clone();
        let id = uuid::Uuid::new_v4().to_string();
        self.forking = true;
        self.status = "Creating fork…".into();
        cx.spawn_in(window,async move|this,cx|{
            let transfer_key=key.clone();
            let result=cx.background_executor().spawn(async move{
                let now=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as i64;
                chat_fork::fork(&store,ForkRequest{profile:&profile,source:&source,conversation:&conversation,title:&title,key:key.as_ref(),id:&id,selected,now})
            }).await;
            let _=cx.update(|window,cx|this.update(cx,|this,cx|{
                this.forking=false;
                match result {
                    Err(error)=>this.status=format!("Could not fork the chat: {error}"),
                    Ok(fork)=>{
                        match Library::load(&this.store){Ok(library)=>this.library=library,Err(error)=>{this.status=format!("Fork was saved; could not refresh the chat list: {error}");cx.notify();return;}}
                        let same_owner=this.active.as_deref()==Some(&owner)&&!this.busy&&!this.active_message_edit_exists()&&this.pending_approval.is_none()&&!this.routines.chat_busy(&owner)&&!this.protection_changing.load(Ordering::Acquire)&&this.library.chats.iter().find(|chat|chat.id==owner).is_some_and(|chat|chat.extra.get("lock")==lock.as_ref())&& (lock.is_none()||this.unlocked.contains_key(&owner));
                        if same_owner {
                            if let Some(key)=transfer_key {this.unlocked.insert(fork.chat.id.clone(),(key,fork.title.clone()));}
                            this.open_chat(fork.chat.id,window,cx);
                            this.status="Fork created.".into();
                        }else{this.status="Fork created in the chat list; your current conversation stayed open.".into();}
                    }
                }
                cx.notify();
            }));
        }).detach();
    }
}
