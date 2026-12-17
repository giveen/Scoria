use super::*;
use scoria::awake::{Awake, State};

pub(super) struct AwakeUi {
    pub service: Option<Arc<Awake>>,
    pub state: State,
    syncing: bool,
    error: String,
}
impl AwakeUi {
    pub fn new(profile: PathBuf) -> Self {
        match Awake::new(profile) {
            Ok(service) => Self {
                state: service.state().unwrap_or_default(),
                service: Some(Arc::new(service)),
                syncing: false,
                error: String::new(),
            },
            Err(error) => Self {
                service: None,
                state: State::default(),
                syncing: false,
                error: error.to_string(),
            },
        }
    }
}
impl Scoria {
    pub(super) fn sync_awake(&mut self, cx: &mut Context<Self>) {
        if self.awake.syncing || self.is_pane || self.routine_worker || self.read_only {
            return;
        }
        let Some(service) = self.awake.service.clone() else {
            return;
        };
        let held = match self
            .routines
            .service
            .as_ref()
            .map(|service| service.list())
            .transpose()
        {
            Ok(items) => items
                .unwrap_or_default()
                .iter()
                .any(|item| !item.paused && item.next > 0),
            Err(error) => {
                self.awake.error = error.to_string();
                return;
            }
        };
        self.awake.syncing = true;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { service.reconcile(held) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.awake.syncing = false;
                let previous = this.awake.state.clone();
                let previous_error = this.awake.error.clone();
                match result {
                    Ok(state) => {
                        this.awake.state = state;
                        this.awake.error.clear();
                    }
                    Err(error) => this.awake.error = error.to_string(),
                }
                if previous != this.awake.state || previous_error != this.awake.error {
                    if let Some(pane) = &this.split {
                        pane.update(cx, |_, cx| cx.notify());
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn toggle_awake(&mut self, lid: bool, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let Some(service) = &self.awake.service else {
            return;
        };
        let state = service.state().unwrap_or_else(|_| self.awake.state.clone());
        if lid && !state.config.on {
            return;
        }
        match service.set(
            if lid { None } else { Some(!state.config.on) },
            Some(if lid {
                !state.config.lid
            } else {
                state.config.lid
            }),
        ) {
            Ok(state) => {
                self.awake.state = state;
                self.awake.error.clear();
                self.sync_awake(cx);
            }
            Err(error) => self.awake.error = error.to_string(),
        }
    }
    pub(super) fn awake_settings(&self, cx: &Context<Self>) -> AnyElement {
        let state = self
            .awake
            .service
            .as_ref()
            .and_then(|service| service.state().ok())
            .unwrap_or_else(|| self.awake.state.clone());
        let mut items = vec![
            self.switch_row(&self.t("settings.awake"), "awake", state.config.on, cx),
            self.hint(self.t("settings.awake.hint")),
        ];
        if self.awake.service.is_some() {
            items.push(self.switch_row(
                &self.t("settings.awake.lid"),
                "awake-lid",
                state.config.on && state.config.lid,
                cx,
            ));
            let platform = if cfg!(target_os = "macos") {
                "mac"
            } else if cfg!(target_os = "windows") {
                "windows"
            } else {
                "linux"
            };
            items.push(self.hint(self.t(&format!("settings.awake.lid.{platform}"))));
        }
        let error = if self.awake.error.is_empty() {
            &state.error
        } else {
            &self.awake.error
        };
        if !error.is_empty() {
            items.push(self.hint(error.clone()));
        }
        self.block(items)
    }
}
