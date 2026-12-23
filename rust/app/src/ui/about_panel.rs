use super::*;
use scoria::about::{ENGINE, Info, LINKS};
use scoria::updater::{self, InstallHost, InstallOutcome, InstallPlan, Offer};

#[derive(Clone)]
pub enum AboutCommand {
    Copy,
    Folder,
    Link(usize),
    CheckUpdate,
    InstallUpdate,
}

#[derive(Clone, Default)]
enum UpdateUi {
    #[default]
    Idle,
    Busy,
    UpToDate,
    Failed(String),
    Ready(Offer),
    After(Offer),
    Installing(Offer),
    Going(Offer),
}

#[derive(Default)]
pub(super) struct AboutUi {
    info: Option<Info>,
    copying: bool,
    copied: bool,
    epoch: u64,
    update: UpdateUi,
    update_epoch: u64,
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

struct AboutInstallHost<'a> {
    app: &'a App,
}
impl InstallHost for AboutInstallHost<'_> {
    fn run_file(&mut self, path: &std::path::Path, args: &[&str]) -> anyhow::Result<()> {
        std::process::Command::new(path)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|error| anyhow::anyhow!("Could not start {}: {error}", path.display()))
    }
    fn open_file(&mut self, path: &std::path::Path) -> std::result::Result<(), String> {
        let status = std::process::Command::new("open")
            .arg(path)
            .status()
            .map_err(|error| format!("Could not open {}: {error}", path.display()))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("open exited with {status}"))
        }
    }
    fn browse(&mut self, url: &str) {
        self.app.open_url(url);
    }
    fn quit(&mut self) {
        self.app.quit();
    }
}

impl Scoria {
    pub(super) fn update_pill_view(&self) -> Option<(String, bool)> {
        match &self.about.update {
            UpdateUi::Ready(_) | UpdateUi::Installing(_) | UpdateUi::Going(_) => {
                Some(("Update".to_owned(), false))
            }
            UpdateUi::After(_) => Some(("Waiting for agent…".to_owned(), true)),
            _ => None,
        }
    }
    fn about_busy(&self, cx: &App) -> bool {
        let quick_busy = self.quick.registry.upgrade().is_some_and(|registry| {
            registry.borrow().quick.is_some_and(|shell| {
                shell
                    .read_with(cx, |shell, cx| shell.busy(cx))
                    .unwrap_or(true)
            })
        });
        self.busy
            || !self.parked.is_empty()
            || self.split.as_ref().is_some_and(|pane| pane.read(cx).busy)
            || quick_busy
    }

    fn begin_about_install(&mut self, offer: Offer, cx: &mut Context<Self>) {
        self.about.update_epoch = self.about.update_epoch.wrapping_add(1);
        let epoch = self.about.update_epoch;
        self.about.update = UpdateUi::Installing(offer.clone());
        let platform = updater::platform();
        let dir = updater::update_dir();
        let requested = offer.clone();
        let task = cx.background_executor().spawn(async move {
            updater::prepare_install(&platform, &requested, &dir, false)
                .map_err(|error| error.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.about.update_epoch != epoch {
                    return;
                }
                match result {
                    Err(error) => this.about.update = UpdateUi::Failed(error),
                    Ok(InstallPlan::AfterAgent) => {
                        this.about.update = UpdateUi::After(offer.clone())
                    }
                    Ok(plan) => {
                        let outcome = {
                            let app: &App = cx;
                            let mut host = AboutInstallHost { app };
                            updater::complete_install(&plan, &mut host)
                        };
                        this.about.update = match outcome {
                            Ok(InstallOutcome::Ready) => UpdateUi::Ready(offer.clone()),
                            Ok(InstallOutcome::Going) => UpdateUi::Going(offer.clone()),
                            Ok(InstallOutcome::AfterAgent) => UpdateUi::After(offer.clone()),
                            Err(error) => UpdateUi::Failed(error.to_string()),
                        };
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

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
                if let Some((key, href)) = LINKS.get(index) {
                    if *key == "changelog" {
                        self.whats_new_open = true;
                    } else {
                        cx.open_url(href);
                    }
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
            AboutCommand::CheckUpdate => {
                if matches!(&self.about.update, UpdateUi::Busy | UpdateUi::Installing(_)) {
                    return;
                }
                self.about.update_epoch = self.about.update_epoch.wrapping_add(1);
                let epoch = self.about.update_epoch;
                self.about.update = UpdateUi::Busy;
                let platform = updater::platform();
                let version = env!("CARGO_PKG_VERSION").to_owned();
                let task = cx.background_executor().spawn(async move {
                    let transport =
                        updater::HttpTransport::new(&version).map_err(|error| error.to_string())?;
                    let found = updater::check_for_update(&transport, &platform, &version)
                        .map_err(|error| error.to_string())?;
                    let Some(offer) = found else {
                        return Ok::<Option<Offer>, String>(None);
                    };
                    if platform != "linux" {
                        let cancel = std::sync::atomic::AtomicBool::new(false);
                        updater::stage_update(
                            &offer,
                            &updater::update_dir(),
                            &transport,
                            &cancel,
                            &mut |_, _| {},
                        )
                        .map_err(|error| error.to_string())?;
                    }
                    Ok(Some(offer))
                });
                cx.spawn(async move |this, cx| {
                    let result = task.await;
                    let _ = this.update(cx, |this, cx| {
                        if this.about.update_epoch != epoch {
                            return;
                        }
                        this.about.update = match result {
                            Ok(None) => UpdateUi::UpToDate,
                            Ok(Some(offer)) => UpdateUi::Ready(offer),
                            Err(error) => UpdateUi::Failed(error),
                        };
                        cx.notify();
                    });
                })
                .detach();
            }
            AboutCommand::InstallUpdate => {
                // Pressing the button while waiting cancels the pending install, as Source does.
                if let UpdateUi::After(offer) = self.about.update.clone() {
                    self.about.update_epoch = self.about.update_epoch.wrapping_add(1);
                    self.about.update = UpdateUi::Ready(offer);
                    cx.notify();
                    return;
                }
                if let UpdateUi::Ready(offer) = self.about.update.clone() {
                    if self.about_busy(cx) {
                        self.about.update = UpdateUi::After(offer.clone());
                        self.about.update_epoch = self.about.update_epoch.wrapping_add(1);
                        let epoch = self.about.update_epoch;
                        cx.spawn(async move |this, cx| {
                            loop {
                                cx.background_executor().timer(updater::WAIT_INTERVAL).await;
                                let waiting = this.update(cx, |this, cx| {
                                    if this.about.update_epoch != epoch {
                                        return false;
                                    }
                                    let UpdateUi::After(offer) = this.about.update.clone() else {
                                        return false;
                                    };
                                    if this.about_busy(cx) {
                                        return true;
                                    }
                                    this.begin_about_install(offer, cx);
                                    false
                                });
                                if !matches!(waiting, Ok(true)) {
                                    break;
                                }
                            }
                        })
                        .detach();
                    } else {
                        self.begin_about_install(offer, cx);
                    }
                }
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
        if matches!(self.about.update, UpdateUi::Idle) {
            let check_label = if self.dictionaries.contains_key("update.check") {
                self.t("update.check")
            } else {
                "Check for updates".to_owned()
            };
            actions = actions.child(
                div()
                    .rounded(design(10.))
                    .bg(rgba((p.text << 8) | 20))
                    .child(self.button_colored(
                        "check-update",
                        check_label,
                        Command::About(AboutCommand::CheckUpdate),
                        p.text,
                        cx,
                    )),
            );
        }
        rows.push(actions.into_any_element());
        if !matches!(self.about.update, UpdateUi::Idle) {
            rows.push(self.about_update_section(cx));
        }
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
                                .child(
                                    svg()
                                        .path("arrow-up-right.svg")
                                        .size(design(12.))
                                        .text_color(rgb(p.muted)),
                                ),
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

    fn about_update_section(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let check_label = if self.dictionaries.contains_key("update.check") {
            self.t("update.check")
        } else {
            "Check for updates".to_owned()
        };
        let wrapped = |id: &'static str, label: String, command: AboutCommand| {
            div()
                .rounded(design(10.))
                .bg(rgba((p.text << 8) | 20))
                .child(self.button_colored(id, label, Command::About(command), p.text, cx))
                .into_any_element()
        };
        let mut message: Option<String> = None;
        let mut buttons = div().flex().flex_wrap().gap(design(8.));
        match &self.about.update {
            UpdateUi::Idle => {
                buttons = buttons.child(wrapped(
                    "check-update",
                    check_label,
                    AboutCommand::CheckUpdate,
                ));
            }
            UpdateUi::Busy => {
                message = Some(if self.dictionaries.contains_key("update.checking") {
                    self.t("update.checking")
                } else {
                    "Checking for updates…".to_owned()
                });
            }
            UpdateUi::UpToDate => {
                message = Some(if self.dictionaries.contains_key("update.latest") {
                    self.t("update.latest")
                } else {
                    "Scoria is up to date.".to_owned()
                });
                buttons = buttons.child(wrapped(
                    "check-update",
                    check_label,
                    AboutCommand::CheckUpdate,
                ));
            }
            UpdateUi::Failed(error) => {
                let prefix = if self.dictionaries.contains_key("update.failed") {
                    self.t("update.failed")
                } else {
                    "Update check failed:".to_owned()
                };
                message = Some(format!("{prefix} {error}"));
                buttons = buttons.child(wrapped(
                    "check-update",
                    check_label,
                    AboutCommand::CheckUpdate,
                ));
            }
            UpdateUi::Ready(offer) => {
                let platform = updater::platform();
                let key = match platform.as_str() {
                    "darwin" => "update.ready.mac",
                    "linux" => "update.ready.linux",
                    _ => "update.ready.win",
                };
                message = Some(self.t(key).replace("{version}", &offer.version));
                buttons = buttons.child(wrapped(
                    "install-update",
                    self.t("update.ready"),
                    AboutCommand::InstallUpdate,
                ));
            }
            UpdateUi::After(_) => {
                message = Some(self.t("update.after.hint"));
                buttons = buttons.child(wrapped(
                    "install-update",
                    self.t("update.after"),
                    AboutCommand::InstallUpdate,
                ));
            }
            UpdateUi::Installing(offer) | UpdateUi::Going(offer) => {
                message = Some(self.t("update.going").replace("{version}", &offer.version));
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(design(6.))
            .my(design(8.))
            .when_some(message, |section, text| section.child(self.hint(text)))
            .child(buttons)
            .into_any_element()
    }
}
