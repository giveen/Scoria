use super::*;
use scoria::about::{ENGINE, Info, LINKS};

#[derive(Clone)]
pub enum AboutCommand {
    Copy,
    Folder,
    Link(usize),
}

#[derive(Default)]
pub(super) struct AboutUi {
    info: Option<Info>,
    copying: bool,
    copied: bool,
    epoch: u64,
    link_focus: Vec<FocusHandle>,
}

impl AboutUi {
    pub(super) fn new(cx: &mut Context<Scoria>) -> Self {
        Self {
            link_focus: (0..LINKS.len()).map(|_| cx.focus_handle()).collect(),
            ..Self::default()
        }
    }
}

impl Scoria {
    pub(super) fn start_about(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_executor().spawn(async { Info::current() });
        cx.spawn(async move |this, cx| {
            let info = task.await;
            let _ = this.update(cx, |this, cx| {
                this.about.info = Some(info);
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn about_command(&mut self, command: AboutCommand, cx: &mut Context<Self>) {
        match command {
            AboutCommand::Link(index) => {
                if let Some((_, href)) = LINKS.get(index) {
                    cx.open_url(href);
                }
            }
            AboutCommand::Folder => {
                let folder = scoria::model::chats_home();
                let task = cx
                    .background_executor()
                    .spawn(async move { std::fs::create_dir_all(&folder).map(|_| folder) });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(folder) => cx.open_with_system(&folder),
                            Err(error) => {
                                this.status = format!("Could not open chats folder: {error}")
                            }
                        };
                        cx.notify();
                    });
                })
                .detach();
            }
            AboutCommand::Copy => {
                let Some(info) = self.about.info.clone().filter(|_| !self.about.copying) else {
                    return;
                };
                self.about.copying = true;
                self.about.epoch = self.about.epoch.wrapping_add(1);
                let epoch = self.about.epoch;
                let manager = self.basalt.status_reader();
                let servers = self.mcp.connection_statuses();
                let language = self.prefs.language.clone();
                let task = cx.background_executor().spawn(async move {
                    let status = manager.and_then(|manager| manager.status().ok());
                    info.details(&language, status.as_ref(), &servers)
                });
                cx.spawn(async move |this, cx| {
                    let details = task.await;
                    let _ = this.update(cx, |this, cx| {
                        if this.about.epoch == epoch {
                            cx.write_to_clipboard(ClipboardItem::new_string(details));
                            this.about.copying = false;
                            this.about.copied = true;
                            cx.notify();
                        }
                    });
                    cx.background_executor()
                        .timer(Duration::from_millis(1600))
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        if this.about.epoch == epoch {
                            this.about.copied = false;
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }
    pub(super) fn about_settings(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = self.palette();
        let version = self
            .t("about.version")
            .replace("{version}", env!("CARGO_PKG_VERSION"));
        let mut rows = vec![
            div()
                .flex()
                .items_center()
                .gap(design(14.))
                .pb(design(12.))
                .child(
                    img(SharedString::from("scoria.png"))
                        .size(design(56.))
                        .rounded(design(13.)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .child(
                            div()
                                .text_size(design(26.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Scoria"),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(design(8.))
                                .text_size(design(13.5))
                                .text_color(rgb(p.muted))
                                .child(version)
                                .child(
                                    div()
                                        .px(design(7.))
                                        .rounded(design(9.))
                                        .bg(rgb(p.raised))
                                        .text_size(design(11.5))
                                        .child(self.t("about.beta")),
                                ),
                        ),
                )
                .into_any_element(),
            self.hint(self.t("about.text")),
        ];
        let fact = |label: String, value: String| {
            div()
                .flex()
                .justify_between()
                .gap(design(24.))
                .py(design(9.))
                .border_b(design(1.))
                .border_color(rgb(p.border))
                .text_size(design(13.5))
                .child(div().flex_shrink_0().child(label))
                .child(
                    div()
                        .min_w_0()
                        .text_right()
                        .text_color(rgb(p.muted))
                        .child(value),
                )
                .into_any_element()
        };
        if let Some(info) = &self.about.info {
            rows.push(fact(self.t("about.system"), info.system_fact()));
            rows.push(fact(self.t("about.engine"), ENGINE.into()));
        }
        rows.push(fact(self.t("about.data"), self.t("about.data.text")));
        let mut actions = div().flex().flex_wrap().gap(design(8.)).my(design(12.));
        if self.about.info.is_some() {
            actions = actions.child(
                div()
                    .rounded(design(10.))
                    .bg(rgba((p.text << 8) | 20))
                    .child(self.button_colored(
                        "copy-about",
                        self.t(if self.about.copied {
                            "about.copied"
                        } else {
                            "about.copy"
                        }),
                        Command::About(AboutCommand::Copy),
                        p.text,
                        cx,
                    )),
            );
        }
        actions = actions.child(
            div()
                .rounded(design(10.))
                .bg(rgba((p.text << 8) | 20))
                .child(self.button_colored(
                    "about-folder",
                    self.t("about.data.open"),
                    Command::About(AboutCommand::Folder),
                    p.text,
                    cx,
                )),
        );
        rows.push(actions.into_any_element());
        rows.push(
            div()
                .flex()
                .flex_wrap()
                .gap(design(8.))
                .children(LINKS.iter().enumerate().map(|(index, (key, _))| {
                    let title = self.t(&format!("about.{key}"));
                    let focus = self.about.link_focus[index].clone();
                    div()
                        .id(SharedString::from(format!("about-link-{key}")))
                        .w(relative(0.49))
                        .min_w_0()
                        .py(design(10.))
                        .pl(design(14.))
                        .pr(design(12.))
                        .rounded(design(14.))
                        .bg(rgba((p.text << 8) | 11))
                        .hover(|style| style.bg(rgba((p.text << 8) | 20)))
                        .border(design(2.))
                        .border_color(rgba(0))
                        .focus_visible(|style| style.border_color(rgb(p.accent)))
                        .track_focus(&self.about.link_focus[index])
                        .tab_stop(true)
                        .role(Role::Link)
                        .aria_label(title.clone())
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            window.focus(&focus, cx);
                            this.about_command(AboutCommand::Link(index), cx)
                        }))
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .gap(design(10.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(design(2.))
                                        .child(
                                            div()
                                                .text_size(design(14.))
                                                .line_height(design(19.))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .text_size(design(12.5))
                                                .line_height(design(17.))
                                                .text_color(rgb(p.muted))
                                                .child(self.t(&format!("about.{key}.hint"))),
                                        ),
                                )
                                .child("↗"),
                        )
                }))
                .into_any_element(),
        );
        rows.push(
            div()
                .mt(design(14.))
                .text_size(design(12.5))
                .line_height(design(18.))
                .text_color(rgb(p.muted))
                .child(self.t("about.licence"))
                .into_any_element(),
        );
        rows.push(
            div()
                .mt(design(4.))
                .text_size(design(12.5))
                .line_height(design(18.))
                .text_color(rgb(p.muted))
                .child(self.t("about.rights"))
                .into_any_element(),
        );
        rows
    }
}
