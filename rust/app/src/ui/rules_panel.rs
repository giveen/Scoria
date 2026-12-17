use super::*;
use scoria::{
    rules::{self, editor as ed},
    rules_store::Snapshot,
};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    When,
    Step,
    Field(usize),
    Op(usize),
    Shell(usize),
    Model,
}
#[derive(Clone)]
pub enum RulesCommand {
    Scope(bool),
    New,
    Edit(usize),
    Toggle(usize),
    Save,
    Back,
    Discard,
    Delete,
    Trust,
    Folder,
    Import,
    Ask,
    Revise,
    Adapt,
    Try,
    Menu(Pick),
    Choose(Pick, String),
    Library(bool),
    Add(String, String),
    Remove(String, usize),
    Move(String, usize, usize),
}
pub(super) struct Editing {
    pub(super) rule: Value,
    pub(super) id: Value,
    pub(super) draft: bool,
    pub(super) words: String,
    pub(super) pasted: String,
}
#[derive(Default)]
pub(super) struct RulesUi {
    pub(super) view: super::rules_view::RulesViewState,
    pub(super) project_scope: bool,
    pub(super) project: Option<PathBuf>,
    pub(super) file: Option<PathBuf>,
    digest: Option<String>,
    pub(super) trusted: bool,
    pub(super) rules: Vec<Value>,
    pub(super) editing: Option<Editing>,
    pub(super) menu: Option<Pick>,
    pub(super) library: Option<bool>,
    revision: u64,
    pub(super) edit_epoch: u64,
    pub(super) loading: bool,
    pub(super) status: String,
    pub(super) past_status: Option<String>,
    pub(super) delete_until: Option<Instant>,
    pub(super) past: Vec<Value>,
    pub(super) authoring: Option<Arc<AtomicBool>>,
    pub(super) model: String,
    pub(super) authoring_note: Option<String>,
    pub(super) checked_rule: String,
    pub(super) issues: Vec<Value>,
    pub(super) validation_error: Option<String>,
    pub(super) validating: bool,
    validation_cancel: Option<Arc<AtomicBool>>,
    pub(super) wall_kinds: Vec<String>,
    pub(super) wall_checked: String,
    wall_cancel: Option<Arc<AtomicBool>>,
    imported_count: Option<usize>,
}
impl Drop for RulesUi {
    fn drop(&mut self) {
        for cancel in [&self.authoring, &self.validation_cancel, &self.wall_cancel]
            .into_iter()
            .flatten()
        {
            cancel.store(true, Ordering::Release);
        }
    }
}
impl Scoria {
    fn rule_wall_validate(&mut self, cx: &mut Context<Self>) {
        let list = self.rules_ui.rules.clone();
        let key = ed::serialize(&json!(list));
        if key == self.rules_ui.wall_checked {
            return;
        }
        if let Some(cancel) = self.rules_ui.wall_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.rules_ui.wall_cancel = Some(cancel.clone());
        self.rules_ui.wall_checked = key.clone();
        self.rules_ui.wall_kinds.clear();
        let current = cancel.clone();
        let imported = self.rules_ui.imported_count.take();
        let task = cx.background_executor().spawn(async move {
            anyhow::ensure!(
                !cancel.load(Ordering::Acquire),
                "Rules validation cancelled"
            );
            let mut matcher = rules::Matcher::new(&cancel);
            list.iter()
                .map(|rule| ed::kind(rule, &mut matcher).map(str::to_owned))
                .collect::<anyhow::Result<Vec<_>>>()
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.rules_ui.wall_checked != key
                    || !this
                        .rules_ui
                        .wall_cancel
                        .as_ref()
                        .is_some_and(|cancel| Arc::ptr_eq(cancel, &current))
                {
                    return;
                }
                this.rules_ui.wall_cancel = None;
                match result {
                    Ok(kinds) => {
                        if let Some(count) = imported {
                            let wrong = kinds
                                .iter()
                                .skip(kinds.len().saturating_sub(count))
                                .filter(|kind| kind.as_str() == "wrong")
                                .count();
                            this.rules_ui.status = this
                                .rule_t("brought")
                                .replace("{count}", &count.to_string())
                                .replace("{wrong}", &wrong.to_string());
                        }
                        this.rules_ui.wall_kinds = kinds;
                    }
                    Err(error) => this.rules_ui.status = error.to_string(),
                };
                cx.notify();
            });
        })
        .detach();
    }
    fn rule_validate(&mut self, cx: &mut Context<Self>) {
        let Some(rule) = self.rules_ui.editing.as_ref().map(|edit| edit.rule.clone()) else {
            if let Some(cancel) = self.rules_ui.validation_cancel.take() {
                cancel.store(true, Ordering::Release);
            }
            self.rules_ui.checked_rule.clear();
            self.rules_ui.issues.clear();
            self.rules_ui.validation_error = None;
            self.rules_ui.validating = false;
            return;
        };
        let key = ed::serialize(&rule);
        if key == self.rules_ui.checked_rule {
            return;
        }
        if let Some(cancel) = self.rules_ui.validation_cancel.take() {
            cancel.store(true, Ordering::Release);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.rules_ui.validation_cancel = Some(cancel.clone());
        self.rules_ui.checked_rule = key.clone();
        self.rules_ui.issues.clear();
        self.rules_ui.validation_error = None;
        self.rules_ui.validating = true;
        let current = cancel.clone();
        let task = cx.background_executor().spawn(async move {
            anyhow::ensure!(
                !cancel.load(Ordering::Acquire),
                "Rules validation cancelled"
            );
            rules::issues(&rule, &mut rules::Matcher::new(&cancel))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.rules_ui.checked_rule != key
                    || !this
                        .rules_ui
                        .validation_cancel
                        .as_ref()
                        .is_some_and(|cancel| Arc::ptr_eq(cancel, &current))
                {
                    return;
                }
                this.rules_ui.validating = false;
                this.rules_ui.validation_cancel = None;
                match result {
                    Ok(issues) => this.rules_ui.issues = issues,
                    Err(error) => this.rules_ui.validation_error = Some(error.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn rule_t(&self, key: &str) -> String {
        self.t(&format!("rules.{key}"))
    }
    fn rule_runtime(&self, cx: &App) -> anyhow::Result<rules::RulesRuntime> {
        cx.try_global::<crate::rule_app::RuleApp>()
            .map(|app| app.runtime.clone())
            .ok_or_else(|| anyhow::anyhow!("Rules runtime is unavailable"))
    }
    fn rule_project(&self) -> Option<PathBuf> {
        if self.plain_chat() {
            return None;
        }
        let folder = if let Some(chat) = self
            .active
            .as_ref()
            .and_then(|id| self.library.chats.iter().find(|chat| &chat.id == id))
        {
            if chat.space.is_some() {
                return None;
            }
            chat.folder.as_str()
        } else {
            self.prefs.workspace.as_str()
        };
        let folder = PathBuf::from(folder);
        folder.is_absolute().then_some(folder)
    }
    fn rule_job<T: Send + 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        job: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, anyhow::Result<T>, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let task = cx.background_executor().spawn(async move { job() });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ =
                cx.update(|window, cx| this.update(cx, |this, cx| done(this, result, window, cx)));
        })
        .detach();
    }
    pub(super) fn open_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.store.read("native-rules-model") {
            Ok(value) => {
                self.rules_ui.model = value
                    .and_then(|value| value.as_str().map(str::to_owned))
                    .unwrap_or_default()
            }
            Err(error) => self.rules_ui.status = error.to_string(),
        }
        self.rules_ui.project = self.rule_project();
        if self.rules_ui.project.is_none() {
            self.rules_ui.project_scope = false
        }
        for (key, placeholder) in [("rules-ask", "ask"), ("rules-revise", "revise")] {
            if !self.inputs.contains_key(key) {
                self.make_input(key, "", true, window, cx)
            }
            let placeholder = self.rule_t(placeholder);
            self.inputs[key].update(cx, |input, cx| {
                super::rules_view::configure_rule_input(key, input, cx);
                input.set_placeholder(placeholder, cx);
                input.set_submit_on_enter(true, cx)
            });
        }
        self.rules_reload(window, cx);
    }
    fn rules_reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let runtime = match self.rule_runtime(cx) {
            Ok(runtime) => runtime,
            Err(error) => {
                self.rules_ui.status = error.to_string();
                return;
            }
        };
        let project = self
            .rules_ui
            .project
            .clone()
            .filter(|_| self.rules_ui.project_scope);
        self.rules_ui.revision = self.rules_ui.revision.wrapping_add(1);
        let revision = self.rules_ui.revision;
        self.rules_ui.loading = true;
        self.rule_job(
            window,
            cx,
            move || match project {
                Some(folder) => runtime.service().project(&folder, true),
                None => Ok(runtime.service().user()),
            },
            move |this, result, _, cx| {
                if this.rules_ui.revision != revision {
                    return;
                }
                this.rules_ui.loading = false;
                match result {
                    Ok(snapshot) => this.rules_snapshot(snapshot, cx),
                    Err(error) => this.rules_ui.status = error.to_string(),
                };
                cx.notify();
            },
        );
    }
    fn rules_snapshot(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.rules_ui.file = snapshot.file;
        self.rules_ui.digest = snapshot.digest;
        self.rules_ui.trusted = snapshot.trusted.unwrap_or(true);
        self.rules_ui.rules = snapshot
            .rules
            .iter()
            .map(|rule| {
                ed::scoped(
                    rule,
                    if self.rules_ui.project_scope {
                        "project"
                    } else {
                        "user"
                    },
                )
            })
            .collect();
        if let Some(error) = snapshot.error {
            self.rules_ui.status = error
        }
        self.rule_wall_validate(cx);
    }
    fn rule_input(
        &mut self,
        key: &str,
        text: &str,
        multiline: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = if multiline {
            text.to_owned()
        } else {
            text.replace(['\r', '\n'], " ")
        };
        if self
            .inputs
            .get(key)
            .is_none_or(|input| input.read(cx).is_multiline() != multiline)
        {
            self.make_input(key, &text, multiline, window, cx)
        } else if let Some(input) = self.inputs.get(key) {
            input.update(cx, |input, cx| input.set_external_text(text, cx));
        }
        self.inputs[key].update(cx, |input, cx| {
            super::rules_view::configure_rule_input(key, input, cx)
        });
    }
    fn rule_edit(&mut self, rule: Value, draft: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_rules_drag(cx);
        self.rules_ui.authoring_note = None;
        self.rules_ui.status.clear();
        self.rules_ui.edit_epoch = self.rules_ui.edit_epoch.wrapping_add(1);
        self.rules_ui.editing = Some(Editing {
            id: rule["id"].clone(),
            rule,
            draft,
            words: String::new(),
            pasted: String::new(),
        });
        self.rules_ui.menu = None;
        self.rules_ui.library = None;
        self.rules_ui.past.clear();
        self.rules_ui.past_status = None;
        self.rules_ui.delete_until = None;
        self.rule_sync_inputs(window, cx);
    }
    fn rule_sync_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &self.rules_ui.editing else {
            return;
        };
        let rule = edit.rule.clone();
        let text = |value: &Value| {
            if scoria::localization::js_truthy(value) {
                ed::display(value)
            } else {
                String::new()
            }
        };
        self.rule_input("rules-name", &text(&rule["name"]), false, window, cx);
        let placeholder = self.rule_t("untitled");
        self.inputs["rules-name"].update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        for part in ["matcher", "ccIf"] {
            self.rule_input(
                &format!("rules-{part}"),
                &text(&rule[part]),
                false,
                window,
                cx,
            )
        }
        for (index, condition) in rule["if"].as_array().into_iter().flatten().enumerate() {
            self.rule_input(
                &format!("rules-if-{index}-value"),
                &text(&condition["value"]),
                false,
                window,
                cx,
            );
        }
        for (index, action) in rule["then"].as_array().into_iter().flatten().enumerate() {
            if action["type"] == "mcp_tool" {
                let label = [&action["server"], &action["tool"]]
                    .into_iter()
                    .filter(|value| scoria::localization::js_truthy(value))
                    .map(ed::display)
                    .collect::<Vec<_>>()
                    .join(" · ");
                self.rule_input(
                    &format!("rules-then-{index}-mcpTool"),
                    if label.is_empty() { "MCP" } else { &label },
                    false,
                    window,
                    cx,
                );
            }
            for part in ["reason", "text", "command", "url", "prompt"] {
                self.rule_input(
                    &format!("rules-then-{index}-{part}"),
                    &text(&action[part]),
                    matches!(part, "command" | "prompt") && action["type"] != "check",
                    window,
                    cx,
                );
            }
        }
        self.rule_validate(cx);
    }
    pub(super) fn rule_input_changed(
        &mut self,
        key: &str,
        value: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(key) = key.strip_prefix("rules-") else {
            return false;
        };
        if matches!(key, "ask" | "revise") {
            cx.notify();
            return true;
        }
        let Some(edit) = &mut self.rules_ui.editing else {
            return true;
        };
        let result = if let Some(key) = key.strip_prefix("if-") {
            key.split_once('-')
                .and_then(|(index, part)| index.parse::<usize>().ok().map(|i| (part, i)))
                .map(|(part, index)| ed::update_text(&mut edit.rule, part, index, value))
        } else if let Some(key) = key.strip_prefix("then-") {
            key.split_once('-')
                .and_then(|(index, part)| index.parse::<usize>().ok().map(|i| (part, i)))
                .map(|(part, index)| ed::update_text(&mut edit.rule, part, index, value))
        } else {
            Some(ed::update_text(&mut edit.rule, key, 0, value))
        };
        if let Some(Err(error)) = result {
            self.rules_ui.status = error.to_string()
        };
        self.rule_validate(cx);
        cx.notify();
        true
    }
    fn rule_save_list(
        &mut self,
        mut list: Vec<Value>,
        close: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            self.rules_ui.imported_count = None;
            self.rules_ui.status = "This profile is read-only".into();
            return;
        }
        let runtime = match self.rule_runtime(cx) {
            Ok(runtime) => runtime,
            Err(error) => {
                self.rules_ui.imported_count = None;
                self.rules_ui.status = error.to_string();
                return;
            }
        };
        for rule in &mut list {
            if let Some(map) = rule.as_object_mut() {
                map.shift_remove("scope");
            }
        }
        let project = self
            .rules_ui
            .project
            .clone()
            .filter(|_| self.rules_ui.project_scope);
        self.rules_ui.loading = true;
        self.rules_ui.revision = self.rules_ui.revision.wrapping_add(1);
        let revision = self.rules_ui.revision;
        self.rule_job(
            window,
            cx,
            move || match project {
                Some(folder) => runtime.service().write_project(&folder, &list),
                None => runtime.service().write_user(&list),
            },
            move |this, result, _, cx| {
                if this.rules_ui.revision != revision {
                    return;
                }
                this.rules_ui.loading = false;
                match result {
                    Ok(snapshot) => {
                        this.rules_snapshot(snapshot, cx);
                        if close {
                            this.rules_ui.editing = None;
                            this.rules_ui.menu = None;
                            this.rules_ui.library = None;
                        }
                    }
                    Err(error) => {
                        this.rules_ui.imported_count = None;
                        this.rules_ui.status = error.to_string();
                    }
                };
                this.rule_validate(cx);
                cx.notify();
            },
        );
    }
    pub(super) fn rules_command(
        &mut self,
        command: RulesCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_rules_drag(cx);
        if self.rules_ui.loading {
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            match command {
                RulesCommand::Scope(project) => {
                    self.rules_ui.edit_epoch = self.rules_ui.edit_epoch.wrapping_add(1);
                    self.rules_ui.project_scope = project && self.rules_ui.project.is_some();
                    self.rules_ui.editing = None;
                    self.rules_ui.status.clear();
                    self.rules_reload(window, cx)
                }
                RulesCommand::New => self.rule_edit(ed::new_rule(), true, window, cx),
                RulesCommand::Edit(index) => {
                    if let Some(rule) = self.rules_ui.rules.get(index).cloned() {
                        self.rule_edit(rule, false, window, cx)
                    }
                }
                RulesCommand::Toggle(index) => {
                    let mut list = self.rules_ui.rules.clone();
                    if let Some(rule) = list.get_mut(index) {
                        rule["on"] = json!(rule["on"] == false);
                        self.rule_save_list(list, false, window, cx)
                    }
                }
                RulesCommand::Save => {
                    let Some(edit) = &self.rules_ui.editing else {
                        return Ok(());
                    };
                    let mut rule = edit.rule.clone();
                    let name = ed::trim(&self.input_text("rules-name", cx)).to_owned();
                    if !name.is_empty() {
                        rule["name"] = json!(name)
                    } else if !scoria::localization::js_truthy(&rule["name"]) {
                        rule["name"] = json!(self.rule_t("untitled"))
                    }
                    let mut list = self.rules_ui.rules.clone();
                    if let Some(at) = list.iter().position(|item| item["id"] == edit.id) {
                        rule["id"] = edit.id.clone();
                        list[at] = rule;
                    } else {
                        rule["id"] = if scoria::localization::js_truthy(&edit.id) {
                            edit.id.clone()
                        } else {
                            ed::new_rule()["id"].clone()
                        };
                        rule["on"] = json!(true);
                        list.push(rule)
                    }
                    self.rule_save_list(list, true, window, cx);
                }
                RulesCommand::Back => {
                    if self.rules_ui.menu.take().is_some() || self.rules_ui.library.take().is_some()
                    {
                        return Ok(());
                    }
                    if self
                        .rules_ui
                        .editing
                        .as_ref()
                        .is_some_and(|edit| !edit.draft)
                    {
                        self.rules_command(RulesCommand::Save, window, cx)
                    } else {
                        self.rules_command(RulesCommand::Discard, window, cx)
                    }
                }
                RulesCommand::Discard => {
                    self.rules_ui.edit_epoch = self.rules_ui.edit_epoch.wrapping_add(1);
                    self.rules_ui.editing = None;
                    self.rules_ui.menu = None;
                    self.rules_ui.library = None;
                    self.rules_ui.past.clear();
                }
                RulesCommand::Delete => {
                    if !self
                        .rules_ui
                        .delete_until
                        .is_some_and(|at| Instant::now() < at)
                    {
                        let until = Instant::now() + Duration::from_secs(4);
                        self.rules_ui.delete_until = Some(until);
                        let epoch = self.rules_ui.edit_epoch;
                        cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(Duration::from_secs(4)).await;
                            let _ = this.update(cx, |this, cx| {
                                if this.rules_ui.edit_epoch == epoch
                                    && this.rules_ui.delete_until == Some(until)
                                {
                                    this.rules_ui.delete_until = None;
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                        return Ok(());
                    }
                    if let Some(edit) = &self.rules_ui.editing {
                        let list = self
                            .rules_ui
                            .rules
                            .iter()
                            .filter(|rule| rule["id"] != edit.id)
                            .cloned()
                            .collect();
                        self.rule_save_list(list, true, window, cx)
                    }
                }
                RulesCommand::Trust => {
                    anyhow::ensure!(!self.read_only, "This profile is read-only");
                    let runtime = self.rule_runtime(cx)?;
                    let folder = self
                        .rules_ui
                        .project
                        .clone()
                        .ok_or_else(|| anyhow::anyhow!("No project is open"))?;
                    let digest = self.rules_ui.digest.clone().ok_or_else(|| {
                        anyhow::anyhow!("Review the project rules before trusting them")
                    })?;
                    self.rules_ui.loading = true;
                    self.rule_job(
                        window,
                        cx,
                        move || runtime.service().trust_project(&folder, &digest),
                        |this, result, _, cx| {
                            this.rules_ui.loading = false;
                            match result {
                                Ok(snapshot) => {
                                    this.rules_snapshot(snapshot, cx);
                                    this.rules_ui.status = this.rule_t("trusted")
                                }
                                Err(error) => this.rules_ui.status = error.to_string(),
                            };
                            cx.notify();
                        },
                    );
                }
                RulesCommand::Menu(pick) => {
                    self.rules_ui.menu = if self.rules_ui.menu.as_ref() == Some(&pick) {
                        None
                    } else {
                        Some(pick)
                    }
                }
                RulesCommand::Choose(pick, value) => {
                    if pick == Pick::Model {
                        self.store.write("native-rules-model", &json!(value))?;
                        self.rules_ui.model = value;
                        self.rules_ui.menu = None;
                        return Ok(());
                    }
                    if let Some(edit) = &mut self.rules_ui.editing {
                        match pick {
                            Pick::When => ed::choose_when(&mut edit.rule, &value)?,
                            Pick::Step => ed::choose_step(&mut edit.rule, &value)?,
                            Pick::Field(index) => ed::choose_field(&mut edit.rule, index, &value)?,
                            Pick::Op(index) => ed::choose_operator(&mut edit.rule, index, &value)?,
                            Pick::Shell(index) => ed::choose_shell(&mut edit.rule, index, &value)?,
                            Pick::Model => {}
                        }
                    }
                    self.rules_ui.menu = None;
                    self.rule_sync_inputs(window, cx);
                }
                RulesCommand::Library(conditions) => {
                    self.rules_ui.library = if self.rules_ui.library == Some(conditions) {
                        None
                    } else {
                        Some(conditions)
                    }
                }
                RulesCommand::Add(part, key) => {
                    if let Some(edit) = &mut self.rules_ui.editing {
                        ed::add_block(
                            &mut edit.rule,
                            &part,
                            &key,
                            if cfg!(windows) {
                                "win32"
                            } else if cfg!(target_os = "macos") {
                                "darwin"
                            } else {
                                "linux"
                            },
                        )?;
                    }
                    self.rules_ui.library = None;
                    self.rule_sync_inputs(window, cx)
                }
                RulesCommand::Remove(part, index) => {
                    if let Some(edit) = &mut self.rules_ui.editing {
                        ed::remove_block(&mut edit.rule, &part, index)?;
                    }
                    self.rule_sync_inputs(window, cx)
                }
                RulesCommand::Move(part, from, to) => {
                    if let Some(edit) = &mut self.rules_ui.editing {
                        ed::move_block(&mut edit.rule, &part, from, to)?;
                    }
                    self.rule_sync_inputs(window, cx)
                }
                RulesCommand::Folder => {
                    if let Some(folder) = self.rules_ui.file.as_ref().and_then(|file| file.parent())
                    {
                        cx.open_with_system(folder);
                    }
                }
                RulesCommand::Import => self.rules_import(window, cx)?,
                RulesCommand::Ask => self.rules_ask(false, false, window, cx)?,
                RulesCommand::Revise => self.rules_ask(true, false, window, cx)?,
                RulesCommand::Adapt => self.rules_ask(false, true, window, cx)?,
                RulesCommand::Try => self.rules_try(window, cx)?,
            }
            Ok(())
        })();
        if let Err(error) = result {
            self.rules_ui.status = error.to_string()
        };
        self.rule_validate(cx);
        cx.notify();
    }
    fn rules_bring(
        &mut self,
        mut rules: Vec<Value>,
        kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(!rules.is_empty(), "{}", self.rule_t("nothing"));
        for rule in &mut rules {
            ed::brought(
                rule,
                if kind == "claude" {
                    "claude-code"
                } else {
                    "pasted"
                },
            )?
        }
        if rules.len() == 1 {
            self.rule_edit(rules.remove(0), true, window, cx);
            if let Some(edit) = &mut self.rules_ui.editing {
                edit.pasted = kind.into()
            }
        } else {
            let fingerprint = |rule: &Value| {
                ed::serialize(&json!([
                    rule["event"],
                    if scoria::localization::js_truthy(&rule["matcher"]) {
                        rule["matcher"].clone()
                    } else {
                        json!("")
                    },
                    rule["then"]
                ]))
            };
            let known = self
                .rules_ui
                .rules
                .iter()
                .map(fingerprint)
                .collect::<std::collections::BTreeSet<_>>();
            let fresh = rules
                .into_iter()
                .filter(|rule| !known.contains(&fingerprint(rule)))
                .collect::<Vec<_>>();
            if fresh.is_empty() {
                self.rules_ui.status = self.rule_t("allThere");
                return Ok(());
            }
            self.rules_ui.imported_count = Some(fresh.len());
            let mut list = self.rules_ui.rules.clone();
            list.extend(fresh);
            self.rule_save_list(list, false, window, cx);
        }
        Ok(())
    }
    fn rules_import(&mut self, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let runtime = self.rule_runtime(cx)?;
        let folder = self.rules_ui.project.clone();
        self.rules_ui.loading = true;
        self.rule_job(
            window,
            cx,
            move || {
                Ok(runtime
                    .service()
                    .store()
                    .claude_imports(folder.as_deref())
                    .into_iter()
                    .flat_map(|source| {
                        rules::import_claude(
                            &source.hooks,
                            &json!({"file":source.file,"scope":source.scope}),
                        )
                    })
                    .collect::<Vec<_>>())
            },
            |this, result, window, cx| {
                this.rules_ui.loading = false;
                match result.and_then(|rules| this.rules_bring(rules, "claude", window, cx)) {
                    Ok(()) => {}
                    Err(error) => this.rules_ui.status = error.to_string(),
                };
                cx.notify();
            },
        );
        Ok(())
    }
    fn rules_builder(
        &self,
    ) -> anyhow::Result<(ProviderConfig, providers::CompletionOptions, Value)> {
        let models = self.offered_models();
        let model = models
            .iter()
            .find(|model| model["id"] == self.rules_ui.model)
            .cloned()
            .or_else(|| self.resolved_model())
            .or_else(|| models.first().cloned())
            .ok_or_else(|| anyhow::anyhow!(self.rule_t("noModel")))?;
        let provider = model["provider"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Model provider is missing"))?;
        let mut config = self
            .shared_providers
            .lock()
            .map_err(|_| anyhow::anyhow!("Provider settings are unavailable"))?
            .get(provider)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!(self.rule_t("noModel")))?;
        config.model = model["api"]
            .as_str()
            .or_else(|| model["id"].as_str())
            .unwrap_or_default()
            .into();
        if provider == "chatgpt" {
            config.base_url = "https://chatgpt.com/backend-api/codex".into()
        }
        let levels = model["efforts"]
            .as_array()
            .filter(|levels| !levels.is_empty())
            .cloned()
            .unwrap_or_else(|| vec![json!("none"), json!("low"), json!("high"), json!("max")]);
        let effort = [
            json!("medium"),
            model["defaultEffort"].clone(),
            json!("high"),
        ]
        .into_iter()
        .find(|level| levels.contains(level))
        .filter(scoria::localization::js_truthy)
        .or_else(|| levels.last().cloned())
        .ok_or_else(|| anyhow::anyhow!("Model has no authoring effort"))?;
        let effort = effort
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Model effort must be text"))?
            .to_owned();
        let options = providers::CompletionOptions {
            session: self.active.clone().unwrap_or_default(),
            route: model.get("route").cloned(),
            usage: Some(scoria::usage::Usage(self.store.clone())),
            usage_name: model["name"].as_str().map(str::to_owned),
            window: matches!(provider, "basalt" | "local" | "custom")
                .then(|| model["context"].as_u64().unwrap_or(131072)),
            max_tokens: Some(1200),
            effort: Some(effort),
            fast: model["fast"] == true,
            speed: Some("standard".into()),
            ultra_effort: model["ultraEffort"].as_str().map(str::to_owned),
            fast_beta: model["fastBeta"].as_str().map(str::to_owned),
            vision: Some(model["vision"] != false),
            thinking: model["thinking"].as_str().map(str::to_owned),
            copilot_side_job: true,
            ..Default::default()
        };
        Ok((config, options, model))
    }
    fn rules_places(&self, cx: &App) -> Value {
        let mut places = serde_json::Map::new();
        if let Some(app) = cx.try_global::<crate::rule_app::RuleApp>() {
            let home = &app.home;
            let isolated = home.starts_with(&self.profile);
            for (name, path) in [
                (
                    "desktop",
                    if isolated {
                        Some(home.join("Desktop"))
                    } else {
                        dirs::desktop_dir()
                    },
                ),
                (
                    "documents",
                    if isolated {
                        Some(home.join("Documents"))
                    } else {
                        dirs::document_dir()
                    },
                ),
                (
                    "downloads",
                    if isolated {
                        Some(home.join("Downloads"))
                    } else {
                        dirs::download_dir()
                    },
                ),
            ] {
                if let Some(path) = path {
                    places.insert(name.into(), json!(path));
                }
            }
            places.insert("home".into(), json!(home));
        }
        for folder in self.library.folders.iter().take(12) {
            if let Some(path) = folder["path"].as_str().filter(|path| !path.is_empty()) {
                let name = folder["name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| path.rsplit(['\\', '/']).next().unwrap_or(path));
                places.insert(format!("project «{name}»"), json!(path));
            }
        }
        Value::Object(places)
    }
    fn rules_ask(
        &mut self,
        revise: bool,
        adapt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        if self.rules_ui.authoring.is_some() {
            return Ok(());
        }
        let text =
            ed::trim(&self.input_text(if revise { "rules-revise" } else { "rules-ask" }, cx))
                .to_owned();
        if !revise && !adapt {
            if text.is_empty() {
                return Ok(());
            }
            if let Some(pasted) = rules::read_pasted(&json!(text)) {
                return self.rules_bring(
                    pasted["rules"].as_array().cloned().unwrap_or_default(),
                    if pasted["kind"] == "claude-code" {
                        "claude"
                    } else {
                        "pasted"
                    },
                    window,
                    cx,
                );
            }
            anyhow::ensure!(
                !text.starts_with(['[', '{']),
                "{}",
                self.rule_t("unreadable")
            );
        } else if revise && text.is_empty() {
            return Ok(());
        }
        let (config, options, _) = self.rules_builder()?;
        let original = self
            .rules_ui
            .editing
            .as_ref()
            .map(|edit| edit.rule.clone())
            .unwrap_or(Value::Null);
        anyhow::ensure!(
            (!revise && !adapt) || original.is_object(),
            "No rule is open"
        );
        let runtime = self.rule_runtime(cx)?;
        let auth = self.auth.service.clone();
        let language = self.prefs.language.clone();
        let places = self.rules_places(cx);
        let cancel = Arc::new(AtomicBool::new(false));
        self.rules_ui.authoring = Some(cancel.clone());
        self.rules_ui.status = if !revise && !adapt {
            self.rule_t("building")
        } else {
            String::new()
        };
        let current = cancel.clone();
        let words = text.clone();
        let edit_epoch = self.rules_ui.edit_epoch;
        self.rule_job(
            window,
            cx,
            move || {
                runtime.work_blocking(cancel, move |job_cancel| {
                    Box::pin(async move {
                        let composer = rules::Composer::new(
                            if cfg!(windows) {
                                "win32"
                            } else if cfg!(target_os = "macos") {
                                "darwin"
                            } else {
                                "linux"
                            },
                            &job_cancel,
                        );
                        let compose_options = rules::CompositionOptions {
                            language: &language,
                            places: Some(&places),
                        };
                        let complete = move |request: rules::CompletionRequest| {
                            crate::rule_app::complete(
                                config.clone(),
                                options.clone(),
                                request.messages,
                                request.cancel,
                                request.deadline,
                                auth.clone(),
                            )
                        };
                        if adapt {
                            composer.adapt(&original, compose_options, complete).await
                        } else if revise {
                            composer
                                .revise(&original, &json!(text), compose_options, complete)
                                .await
                        } else {
                            composer
                                .compose(&json!(text), compose_options, complete)
                                .await
                        }
                    })
                })
            },
            move |this, result, window, cx| {
                if !this
                    .rules_ui
                    .authoring
                    .as_ref()
                    .is_some_and(|cancel| Arc::ptr_eq(cancel, &current))
                {
                    return;
                }
                this.rules_ui.authoring = None;
                if (revise || adapt) && this.rules_ui.edit_epoch != edit_epoch {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(got) => {
                        if let Some(rule) = got.get("rule").filter(|rule| rule.is_object()) {
                            this.cancel_rules_drag(cx);
                            this.rules_ui.status.clear();
                            if revise || adapt {
                                this.rules_ui.authoring_note = Some(if adapt {
                                    this.rule_t("adapted")
                                } else {
                                    this.rule_t("revised").replace("{words}", &words)
                                });
                            }
                            if revise || adapt {
                                if let Some(edit) = &mut this.rules_ui.editing {
                                    edit.rule = rule.clone();
                                }
                                this.rule_sync_inputs(window, cx)
                            } else {
                                this.rule_edit(rule.clone(), true, window, cx);
                                if let Some(edit) = &mut this.rules_ui.editing {
                                    edit.words = words
                                }
                            }
                        } else {
                            this.rules_ui.status = this
                                .rule_t(if adapt {
                                    "notAdapted"
                                } else if revise {
                                    "notRevised"
                                } else {
                                    "notBuilt"
                                })
                                .replace("{why}", got["error"].as_str().unwrap_or_default());
                        }
                    }
                    Err(error) => {
                        this.rules_ui.status = this
                            .rule_t(if adapt {
                                "notAdapted"
                            } else if revise {
                                "notRevised"
                            } else {
                                "notBuilt"
                            })
                            .replace("{why}", &error.to_string())
                    }
                }
                cx.notify();
            },
        );
        Ok(())
    }
    fn rules_try(&mut self, window: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let rule = self
            .rules_ui
            .editing
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("No rule is open"))?
            .rule
            .clone();
        let library = self.library.clone();
        let store = self.store.clone();
        let now = chrono::Utc::now().timestamp_millis();
        let title = self.rule_t("untitled");
        self.rules_ui.past_status = Some(self.rule_t("looking"));
        let edit_epoch = self.rules_ui.edit_epoch;
        self.rule_job(window,cx,move||{
            let mut recent=library.chats.iter().filter(|chat|(if chat.updated!=0{chat.updated}else{chat.created})>=now-7*86400000&&!chat.extra.contains_key("lock")).collect::<Vec<_>>();
            recent.sort_by_key(|chat|std::cmp::Reverse(chat.updated));recent.truncate(60);
            let mut chats=vec![];
            for chat in recent{if let Ok(body)=library.conversation(&store,&chat.id){
                let cwd=chat.space.as_ref().map(|space|PathBuf::from(&chat.folder).join(space)).unwrap_or_else(||PathBuf::from(&chat.folder));
                chats.push(json!({"title":if chat.title.is_empty(){&title}else{&chat.title},"at":chat.updated,"cwd":cwd,"messages":body.messages}));
            }}
            let cancel=AtomicBool::new(false);let mut matcher=rules::Matcher::new(&cancel);
            rules::past(&mut matcher,&rule,&chats,|cwd,path|path.map(|path|{
                if let Some(path)=path.as_str(){let path=std::path::Path::new(path);json!(if path.is_absolute(){path.to_path_buf()}else{PathBuf::from(cwd).join(path)})}else{path.clone()}
            }))
        },move|this,result,_,cx|{
            if this.rules_ui.edit_epoch!=edit_epoch{return}
            match result{Ok(past)=>{this.rules_ui.past_status=Some(if past.is_empty(){this.rule_t("never").replace("{days}","7")}else{this.rule_t("wouldHave").replace("{count}",&past.len().to_string())});this.rules_ui.past=past},Err(error)=>this.rules_ui.past_status=Some(error.to_string())};cx.notify();
        });
        Ok(())
    }
}
