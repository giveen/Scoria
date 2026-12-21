use super::*;
use scoria::notifications::{
    Config, Notifications, Target,
    native::{Event, Native},
};

// The source's --motion-easing (tokens.css), applied within each keyframe segment.
fn notification_ease(progress: f32) -> f32 {
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..20 {
        let u = (lo + hi) * 0.5;
        let x = 0.96 * (1. - u) * (1. - u) * u + u * u * u;
        if x < progress {
            lo = u;
        } else {
            hi = u;
        }
    }
    let u = (lo + hi) * 0.5;
    2.16 * (1. - u) * (1. - u) * u + 3. * (1. - u) * u * u + u * u * u
}

pub(super) struct NotifyUi {
    pub service: Arc<Notifications>,
    pub native: Arc<Native>,
    pub owner: WeakEntity<Scoria>,
    count: u64,
    error: String,
    preview_start: std::time::Instant,
    preview_round: u64,
    preview_visible: bool,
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
            preview_start: std::time::Instant::now(),
            preview_round: 0,
            preview_visible: false,
        }
    }
}
impl Scoria {
    pub(super) fn begin_notification_preview(&mut self) {
        self.notifications.preview_start = std::time::Instant::now();
        self.notifications.preview_round = 0;
        self.notifications.preview_visible = true;
    }
    fn notification_keys(&self, window: &Window, cx: &mut Context<Self>) -> Vec<String> {
        if let Some(keys) = self.quick_looking_keys(window, cx) {
            return keys;
        }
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
                            if let Some(app) = cx.try_global::<crate::rule_app::RuleApp>() {
                                for notice in app.notices() {
                                    let title = scoria::rules::editor::display(&notice.title);
                                    let text = scoria::rules::editor::display(&notice.text);
                                    let result = (|| -> anyhow::Result<()> {
                                        if let Some(note) = this.notifications.service.replied(
                                            &notice.key,
                                            &title,
                                            &text,
                                            false,
                                            &this.t("chat.locked"),
                                        )? {
                                            this.notifications.native.show(note)?;
                                        }
                                        Ok(())
                                    })();
                                    if let Err(error) = result {
                                        this.notifications.error = error.to_string();
                                    }
                                }
                            }
                            let visible = this.settings.as_deref() == Some("notifications")
                                && window.is_visible()
                                && this.notifications.service.config().is_ok_and(|c| c.on);
                            if visible && !this.notifications.preview_visible {
                                this.notifications.preview_start = std::time::Instant::now();
                                this.notifications.preview_round = 0;
                                cx.notify();
                            }
                            this.notifications.preview_visible = visible;
                            let round = this.notifications.preview_start.elapsed().as_millis()
                                as u64
                                / 4200;
                            if visible
                                && !cx.reduce_motion()
                                && round != this.notifications.preview_round
                            {
                                this.notifications.preview_round = round;
                                cx.notify();
                            }
                            let keys = this.notification_keys(window, cx);
                            if let Err(error) = this.notifications.service.looking(keys) {
                                this.notifications.error = error.to_string();
                            }
                            for event in this.notifications.native.drain() {
                                match event {
                                    Event::Open(key) => match scoria::notifications::target(&key) {
                                        Some(Target::Calendar { .. }) => {
                                            if this.open_calendar_reminder(&key, window, cx) {
                                                window.activate_window();
                                                cx.activate(true);
                                            }
                                        }
                                        Some(Target::Chat(id) | Target::Mini(id))
                                            if this
                                                .library
                                                .chats
                                                .iter()
                                                .any(|chat| chat.id == id) =>
                                        {
                                            if this.claim_quick_owner(&id, cx).unwrap_or(true) {
                                                continue;
                                            }
                                            this.settings = None;
                                            this.overlay = None;
                                            this.command(Command::Open(id), window, cx);
                                            window.activate_window();
                                            cx.activate(true);
                                        }
                                        Some(Target::Chat(_) | Target::Mini(_)) => {}
                                        None => {}
                                    },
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
            self.notification_preview(config.on, cx),
            self.hint(self.t("settings.notifications.count")),
            div()
                .flex()
                .items_center()
                .gap(design(12.))
                .when(!config.on, |s| s.opacity(0.45))
                .child(
                    svg()
                        .path("notify-speaker.svg")
                        .size(design(18.))
                        .text_color(rgb(p.muted)),
                )
                .child(self.label(self.t("settings.notifications.sound")))
                .child(div().flex_1())
                .child(
                    div()
                        .id("notification-listen")
                        .h(design(32.))
                        .pl(design(10.))
                        .pr(design(13.))
                        .flex()
                        .items_center()
                        .gap(design(7.))
                        .rounded_full()
                        .bg(rgba((p.text << 8) | 18))
                        .text_size(design(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(config.on && config.sound, |s| {
                            s.focusable()
                                .tab_stop(true)
                                .role(Role::Button)
                                .aria_label(self.t("settings.notifications.listen"))
                                .cursor_pointer()
                                .hover(move |s| s.bg(rgba((p.text << 8) | 28)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.command(Command::NotificationListen, window, cx);
                                }))
                        })
                        .when(!config.on || !config.sound, |s| s.opacity(0.4))
                        .child(
                            svg()
                                .path("notify-speaker.svg")
                                .size(design(15.))
                                .text_color(rgb(p.text)),
                        )
                        .child(self.t("settings.notifications.listen")),
                )
                .child(if config.on {
                    self.switch("sound", config.sound, cx)
                } else {
                    div()
                        .w(design(36.))
                        .h(design(22.))
                        .px(design(3.))
                        .flex()
                        .items_center()
                        .rounded_full()
                        .bg(rgb(p.border))
                        .child(div().size(design(16.)).rounded_full().bg(rgb(p.muted)))
                        .into_any_element()
                })
                .into_any_element(),
        ];
        if !self.notifications.error.is_empty() {
            items.push(self.hint(self.notifications.error.clone()));
        }
        self.block(items)
    }

    fn notification_preview(&self, on: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let light =
            self.prefs.theme == "light" || self.prefs.theme == "system" && !self.system_dark;
        let still = cx.reduce_motion();
        let count = if still {
            2
        } else {
            self.notifications.preview_round % 3 + 1
        };
        let started = self.notifications.preview_start;
        let toast = div()
            .absolute()
            .right(design(12.))
            .bottom(design(52.))
            .w(design(268.))
            .px(design(13.))
            .pt(design(11.))
            .pb(design(12.))
            .rounded(design(12.))
            .shadow_lg()
            .bg(rgba(if light { 0xffffffe6 } else { 0x3a3a3ed1 }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(design(7.))
                    .text_size(design(11.5))
                    .text_color(rgb(p.muted))
                    .child(
                        div()
                            .size(design(15.))
                            .rounded(design(4.))
                            .bg(rgb(0x111111))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path("notify-ghost.svg")
                                    .w(design(9.))
                                    .h(design(10.))
                                    .text_color(rgb(0xffffff)),
                            ),
                    )
                    .child(format!(
                        "Scoria · {}",
                        self.t("settings.notifications.demo.when")
                    )),
            )
            .child(
                div()
                    .mt(design(6.))
                    .text_size(design(13.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.t("settings.notifications.demo.title")),
            )
            .child(
                div()
                    .text_size(design(12.5))
                    .line_height(design(16.875))
                    .text_color(rgb(p.muted))
                    .child(self.t("settings.notifications.demo.text")),
            );
        let toast = if on && !still {
            toast
                .with_animation(
                    "notification-toast",
                    Animation::new(Duration::from_millis(4200)).repeat(),
                    move |el, _| {
                        let t = (started.elapsed().as_secs_f32() / 4.2).fract();
                        let (opacity, offset) = if t < 0.1 {
                            let enter = notification_ease(t / 0.1);
                            (enter, 30. * (1. - enter))
                        } else if t < 0.78 {
                            (1., 0.)
                        } else if t < 0.9 {
                            let fade = notification_ease((t - 0.78) / 0.12);
                            (1. - fade, 16. * fade)
                        } else {
                            (0., 16.)
                        };
                        el.opacity(opacity).right(design(12. - offset))
                    },
                )
                .into_any_element()
        } else {
            toast.opacity(if on { 1. } else { 0. }).into_any_element()
        };
        let badge = div()
            .absolute()
            .right(design(-6.))
            .bottom(design(-5.))
            .size(design(16.))
            .rounded_full()
            .bg(rgb(0xe5484d))
            .text_color(rgb(0xffffff))
            .text_size(design(10.5))
            .font_weight(FontWeight::BOLD)
            .flex()
            .items_center()
            .justify_center()
            .child(count.to_string());
        let badge = if on && !still {
            badge
                .with_animation(
                    "notification-count",
                    Animation::new(Duration::from_millis(4200)).repeat(),
                    move |el, _| {
                        let t = (started.elapsed().as_secs_f32() / 4.2).fract();
                        let scale = if t < 0.08 || t >= 0.22 {
                            1.
                        } else if t < 0.14 {
                            1. + 0.35 * notification_ease((t - 0.08) / 0.06)
                        } else {
                            1.35 - 0.35 * notification_ease((t - 0.14) / 0.08)
                        };
                        el.size(design(16. * scale))
                            .text_size(design(10.5 * scale))
                            .right(design(-6. - 8. * (scale - 1.)))
                            .bottom(design(-5. - 8. * (scale - 1.)))
                    },
                )
                .into_any_element()
        } else {
            badge.opacity(if on { 1. } else { 0. }).into_any_element()
        };
        let mut badge = Some(badge);
        div()
            .relative()
            .w_full()
            .h(design(172.))
            .mt(design(16.))
            .mb(design(10.))
            .rounded(design(16.))
            .overflow_hidden()
            .when(!on, |s| s.opacity(0.45))
            .child(
                img(if light {
                    "notify-stage-light.svg"
                } else {
                    "notify-stage-dark.svg"
                })
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Fill),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(design(40.))
                    .rounded_b(design(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(design(12.))
                    .bg(rgba(if light { 0xf5f5f7d9 } else { 0x1e1e22d1 }))
                    .children((0..4).map(|at| {
                        if at == 2 {
                            div()
                                .relative()
                                .size(design(28.))
                                .rounded(design(7.))
                                .bg(rgb(0x111111))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    svg()
                                        .path("notify-ghost.svg")
                                        .w(design(16.))
                                        .h(design(17.))
                                        .text_color(rgb(0xffffff)),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .bottom(design(-6.))
                                        .left(design(9.))
                                        .right(design(9.))
                                        .h(design(3.))
                                        .rounded(design(2.))
                                        .bg(rgba((p.text << 8) | 115)),
                                )
                                .children(badge.take())
                                .into_any_element()
                        } else {
                            div()
                                .size(design(28.))
                                .rounded(design(7.))
                                .bg(rgba((p.text << 8) | 23))
                                .into_any_element()
                        }
                    })),
            )
            .child(toast)
            .into_any_element()
    }
}
