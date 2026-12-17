use super::*;
use scoria::notifications::{
    Config, Notifications,
    native::{Event, Native},
};

pub(super) struct NotifyUi {
    pub service: Arc<Notifications>,
    pub native: Arc<Native>,
    pub owner: WeakEntity<Scoria>,
    count: u64,
    error: String,
}
impl NotifyUi {
    pub fn new(profile: PathBuf, fallback: Config, owner: WeakEntity<Scoria>) -> Self {
        let store = Store::new(profile);
        let error = match store.read("notify") {
            Ok(None) => store
                .update("notify", |before| Ok(before.unwrap_or(json!(fallback))))
                .err()
                .map(|e| e.to_string())
                .unwrap_or_default(),
            Err(error) => error.to_string(),
            _ => String::new(),
        };
        Self {
            service: Arc::new(Notifications::new(store)),
            native: Arc::new(Native::default()),
            owner,
            count: u64::MAX,
            error,
        }
    }
}
impl Scoria {
    fn notification_keys(&self, window: &Window, cx: &mut Context<Self>) -> Vec<String> {
        if !window.is_window_active() || !window.is_visible() {
            return Vec::new();
        }
        let mut ids = Vec::new();
        if !self.is_pane && !self.routine_worker {
            ids.extend(self.active.clone());
            if self.split_open
                && let Some(pane) = &self.split
            {
                ids.extend(pane.read(cx).active.clone());
            }
        } else if let Some(owner) = self.notifications.owner.upgrade() {
            let owner = owner.read(cx);
            ids.extend(owner.active.clone());
            if owner.split_open {
                if self.routine_worker {
                    if let Some(pane) = &owner.split {
                        ids.extend(pane.read(cx).active.clone());
                    }
                } else {
                    ids.extend(self.active.clone());
                }
            }
        }
        ids.into_iter().map(|id| format!("chat:{id}")).collect()
    }
    pub(super) fn notify_reply(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        let Some(id) = &self.active else {
            return;
        };
        let key = format!("chat:{id}");
        let (title, private) = self
            .library
            .chats
            .iter()
            .find(|chat| &chat.id == id)
            .map(|chat| (chat.title.clone(), chat.extra.contains_key("lock")))
            .unwrap_or_default();
        let keys = self.notification_keys(window, cx);
        let result = (|| -> anyhow::Result<()> {
            self.notifications.service.looking(keys)?;
            if let Some(note) = self.notifications.service.replied(
                &key,
                &title,
                text,
                private,
                &self.t("chat.locked"),
            )? {
                self.notifications.native.show(note)?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.notifications.error = error.to_string();
        }
    }
    pub(super) fn start_notifications(&mut self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                if cx
                    .update(|window, cx| {
                        this.update(cx, |this, cx| {
                            if this.is_pane || this.routine_worker {
                                return;
                            }
                            let keys = this.notification_keys(window, cx);
                            if let Err(error) = this.notifications.service.looking(keys) {
                                this.notifications.error = error.to_string();
                            }
                            for event in this.notifications.native.drain() {
                                match event {
                                    Event::Open(key) => {
                                        if let Some(id) = key.strip_prefix("chat:")
                                            && this.library.chats.iter().any(|chat| chat.id == id)
                                        {
                                            this.settings = None;
                                            this.overlay = None;
                                            this.command(Command::Open(id.to_owned()), window, cx);
                                            window.activate_window();
                                            cx.activate(true);
                                        }
                                    }
                                    Event::Error(error) => {
                                        this.notifications.error = error;
                                        cx.notify();
                                    }
                                }
                            }
                            if let Ok(count) = this.notifications.service.count()
                                && this.notifications.count != count
                            {
                                this.notifications.count = count;
                                if let Err(error) = this.notifications.native.badge(count) {
                                    this.notifications.error = error.to_string();
                                }
                                cx.notify();
                            }
                        })
                    })
                    .is_err()
                    || this.upgrade().is_none()
                {
                    break;
                }
            }
        })
        .detach();
    }
    pub(super) fn toggle_notification(&mut self, sound: bool) {
        if self.read_only {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            let previous = self.notifications.service.config()?;
            if sound && !previous.on {
                return Ok(());
            }
            let config = self.notifications.service.set(
                if sound { None } else { Some(!previous.on) },
                if sound { Some(!previous.sound) } else { None },
            )?;
            self.prefs.notifications = config.on;
            self.prefs.sound = config.sound;
            self.notifications.error.clear();
            if sound && config.on && config.sound {
                self.notifications.native.play()?;
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.notifications.error = error.to_string();
        }
    }
    pub(super) fn listen_notification(&mut self) {
        if let Ok(config) = self.notifications.service.config()
            && config.on
            && config.sound
            && let Err(error) = self.notifications.native.play()
        {
            self.notifications.error = error.to_string();
        }
    }
    pub(super) fn notification_settings(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let config = self.notifications.service.config().unwrap_or(Config {
            on: self.prefs.notifications,
            sound: self.prefs.sound,
        });
        let mut items = vec![
            self.switch_row(
                &self.t("settings.notifications"),
                "notifications",
                config.on,
                cx,
            ),
            self.hint(self.t("settings.notifications.hint")),
            div()
                .bg(rgb(p.raised))
                .rounded(px(16.))
                .p(px(24.))
                .my(px(16.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(self.hint(format!(
                    "Scoria · {}",
                    self.t("settings.notifications.demo.when")
                )))
                .child(self.label(self.t("settings.notifications.demo.title")))
                .child(self.hint(self.t("settings.notifications.demo.text")))
                .into_any_element(),
            self.hint(self.t("settings.notifications.count")),
            self.switch_row(
                &self.t("settings.notifications.sound"),
                "sound",
                config.on && config.sound,
                cx,
            ),
            self.button(
                "notification-listen",
                self.t("settings.notifications.listen"),
                Command::NotificationListen,
                cx,
            ),
        ];
        if !self.notifications.error.is_empty() {
            items.push(self.hint(self.notifications.error.clone()));
        }
        self.block(items)
    }
}
