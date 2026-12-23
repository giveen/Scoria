use super::*;
use anyhow::Context as _;
use scoria::skills::{Document, Prepared, Skill, Skills};

#[derive(Clone)]
pub enum SkillCommand {
    Refresh,
    Read(String),
    Use(String),
    #[allow(dead_code)]
    Prepare,
    Commit,
    Discard,
    Back,
}
pub(super) struct SkillsUi {
    pub service: Arc<Skills>,
    items: Vec<Skill>,
    document: Option<Document>,
    prepared: Option<Prepared>,
    loading: bool,
    error: String,
    epoch: u64,
}
enum Outcome {
    List(Vec<Skill>),
    Document(Option<Document>),
    Prepared(Prepared),
    Committed(Vec<Skill>),
    Discarded,
}
impl SkillsUi {
    pub fn new(profile: &std::path::Path, fixture: bool) -> Self {
        let home = std::env::var_os("SCORIA_SKILLS_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                if fixture {
                    profile.join("fixture-home")
                } else {
                    dirs::home_dir().unwrap_or_default()
                }
            });
        let chats = std::env::var_os("SCORIA_CHATS_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join("Scoria/Chats"));
        Self {
            service: Arc::new(Skills::new(home, chats, vec![profile.into()])),
            items: Vec::new(),
            document: None,
            prepared: None,
            loading: false,
            error: String::new(),
            epoch: 0,
        }
    }
}
impl Scoria {
    pub(super) fn dismiss_skills(&mut self, cx: &mut Context<Self>) {
        self.skills.epoch = self.skills.epoch.wrapping_add(1);
        self.skills.loading = false;
        self.skills.document = None;
        if let Some(prepared) = self.skills.prepared.take() {
            let service = self.skills.service.clone();
            cx.background_executor()
                .spawn(async move {
                    let _ = service.discard(&prepared.token);
                })
                .detach();
        }
    }
    pub(super) fn skill_command(
        &mut self,
        command: SkillCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let SkillCommand::Use(name) = &command {
            let old = self.composer.read(cx).text();
            let text = if old.is_empty() {
                format!("/{name} ")
            } else {
                format!("{old} /{name} ")
            };
            self.composer
                .update(cx, |input, cx| input.set_text(text, window, cx));
            window.focus(&self.composer.read(cx).focus_handle(cx), cx);
            self.overlay = None;
            self.view = "chats".into();
            return;
        }
        if matches!(command, SkillCommand::Back) {
            self.skills.document = None;
            return;
        }
        if self.skills.loading {
            return;
        }
        let service = self.skills.service.clone();
        let cwd = if let Some(id) = &self.active {
            self.library
                .chats
                .iter()
                .find(|chat| &chat.id == id && chat.space.is_none())
                .map(|chat| PathBuf::from(&chat.folder))
        } else {
            (!self.prefs.workspace.is_empty()).then(|| PathBuf::from(&self.prefs.workspace))
        };
        let url = self.input_text("skill-url", cx);
        let name = self.input_text("skill-name", cx);
        let token = self.skills.prepared.as_ref().map(|s| s.token.clone());
        self.skills.loading = true;
        self.skills.error.clear();
        let epoch = self.skills.epoch;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match command {
                        SkillCommand::Refresh => service.list(cwd.as_deref()).map(Outcome::List),
                        SkillCommand::Read(name) => {
                            service.read(&name, cwd.as_deref()).map(Outcome::Document)
                        }
                        SkillCommand::Prepare => {
                            service.prepare(&url, &name).map(Outcome::Prepared)
                        }
                        SkillCommand::Commit => token
                            .context("No skill is waiting for review")
                            .and_then(|token| service.commit(&token))
                            .and_then(|_| service.list(cwd.as_deref()))
                            .map(Outcome::Committed),
                        SkillCommand::Discard => token
                            .map(|token| service.discard(&token))
                            .transpose()
                            .map(|_| Outcome::Discarded),
                        _ => Ok(Outcome::Discarded),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.skills.epoch != epoch {
                    if let Ok(Outcome::Prepared(prepared)) = result {
                        let service = this.skills.service.clone();
                        cx.background_executor()
                            .spawn(async move {
                                let _ = service.discard(&prepared.token);
                            })
                            .detach();
                    }
                    return;
                }
                this.skills.loading = false;
                match result {
                    Ok(Outcome::List(items)) => this.skills.items = items,
                    Ok(Outcome::Committed(items)) => {
                        this.skills.items = items;
                        this.skills.prepared = None;
                    }
                    Ok(Outcome::Document(document)) => this.skills.document = document,
                    Ok(Outcome::Prepared(prepared)) => this.skills.prepared = Some(prepared),
                    Ok(Outcome::Discarded) => this.skills.prepared = None,
                    Err(error) => this.skills.error = format!("{error:#}"),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn skills_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let query = self.input_text("skill-search", cx).to_lowercase();
        let mut body = Vec::new();
        if self.skills.prepared.is_some() || self.skills.document.is_some() {
            body.push(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(self.label(self.t("skills.title")))
                    .child(self.icon_button(
                        "close-skills",
                        "",
                        "settings-close.svg",
                        13.,
                        Command::Close,
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        if self.skills.loading {
            body.push(self.hint(self.t("skills.loading")));
        }
        if !self.skills.error.is_empty() {
            body.push(self.hint(self.skills.error.clone()));
        }
        if let Some(prepared) = &self.skills.prepared {
            body.push(
                self.label(
                    prepared.skill["name"]
                        .as_str()
                        .unwrap_or("Skill")
                        .to_owned(),
                ),
            );
            body.push(
                self.hint(
                    prepared.skill["description"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                ),
            );
            body.push(
                self.hint(
                    prepared.skill["source"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                ),
            );
            if let Some(scripts) = prepared.skill["scripts"].as_array()
                && !scripts.is_empty()
            {
                body.push(
                    self.hint(
                        self.t("skills.programs").replace(
                            "{items}",
                            &scripts
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", "),
                        ),
                    ),
                );
            }
            body.push(crate::markdown::render(
                prepared.skill["body"].as_str().unwrap_or_default(),
                p,
                false,
                self.size_state.zoom,
            ));
            body.push(
                div()
                    .flex()
                    .justify_end()
                    .child(self.button(
                        "discard-skill",
                        self.t("rules.discard"),
                        Command::Skill(SkillCommand::Discard),
                        cx,
                    ))
                    .child(self.button(
                        "install-skill",
                        if prepared.skill["updated"] == true {
                            self.t("skill.card.replace")
                        } else {
                            self.t("skill.card.add")
                        },
                        Command::Skill(SkillCommand::Commit),
                        cx,
                    ))
                    .into_any_element(),
            );
        } else if let Some(document) = &self.skills.document {
            body.push(self.label(document.skill.name.clone()));
            body.push(self.hint(document.skill.description.clone()));
            body.push(crate::markdown::render(
                &document.body,
                p,
                false,
                self.size_state.zoom,
            ));
            if !document.files.is_empty() {
                body.push(
                    self.hint(
                        self.t("skills.resources")
                            .replace("{items}", &document.files.join(", ")),
                    ),
                );
            }
            body.push(
                div()
                    .flex()
                    .child(self.button(
                        "skill-back",
                        self.t("routine.back"),
                        Command::Skill(SkillCommand::Back),
                        cx,
                    ))
                    .child(self.button(
                        "use-skill",
                        self.t("skills.use"),
                        Command::Skill(SkillCommand::Use(document.skill.name.clone())),
                        cx,
                    ))
                    .into_any_element(),
            );
        } else {
            body.push(
                div()
                    .flex()
                    .items_center()
                    .gap(design(8.))
                    .pb(design(10.))
                    .border_b(design(1.))
                    .border_color(rgb(p.border))
                    .child(
                        div()
                            .px(design(10.))
                            .py(design(4.))
                            .rounded(design(8.))
                            .bg(rgba((p.accent << 8) | 0x26))
                            .flex()
                            .items_center()
                            .gap(design(6.))
                            .child(
                                svg()
                                    .path("skill.svg")
                                    .size(design(14.))
                                    .text_color(rgb(0x8fb6f5)),
                            )
                            .child(
                                div()
                                    .text_size(design(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(0x8fb6f5))
                                    .child(self.t("skills.title")),
                            ),
                    )
                    .child(div().flex_1().child(self.inputs["skill-search"].clone()))
                    .into_any_element(),
            );
            let mut any = false;
            for (index, skill) in self.skills.items.iter().enumerate() {
                if !query.is_empty()
                    && !format!("{} {}", skill.name, skill.description)
                        .to_lowercase()
                        .contains(&query)
                {
                    continue;
                }
                any = true;
                body.push(
                    div()
                        .flex()
                        .flex_col()
                        .gap(design(4.))
                        .child(self.button(
                            format!("skill-{index}"),
                            skill.name.clone(),
                            Command::Skill(SkillCommand::Read(skill.name.clone())),
                            cx,
                        ))
                        .child(self.hint(skill.description.clone()))
                        .into_any_element(),
                );
            }
            if !any {
                body.push(
                    div()
                        .py(design(8.))
                        .flex()
                        .justify_center()
                        .child(self.hint(if query.is_empty() {
                            self.t("skills.none")
                        } else {
                            self.t("skills.noMatch")
                        }))
                        .into_any_element(),
                );
            }
        }
        div()
            .absolute()
            .inset_0()
            .pl(design(if self.sidebar_shown() { 256. } else { 16. }))
            .pt(design(166.))
            .pb(design(20.))
            .pr(design(16.))
            .flex()
            .justify_center()
            .items_start()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.command(Command::Close, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .id("skills-panel")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(design(540.))
                    .max_h(design(620.))
                    .overflow_y_scroll()
                    .p(design(20.))
                    .flex()
                    .flex_col()
                    .gap(design(12.))
                    .rounded(design(24.))
                    .border(design(1.))
                    .border_color(rgb(p.border))
                    .bg(rgb(p.surface))
                    .shadow_lg()
                    .children(body),
            )
            .into_any_element()
    }
}
