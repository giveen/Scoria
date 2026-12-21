//! LAN web access settings and service lifecycle.
use super::*;
use scoria::web_server::{Bridge, WebServer, provider_shim_state, register_keys, register_store};

pub(super) struct WebUi {
    pub(super) service: Option<Arc<WebServer>>,
    pub(super) error: String,
}

impl WebUi {
    pub fn new(profile: PathBuf, store: Store) -> Self {
        let bridge = Arc::new(Bridge::new());
        register_store(&bridge, store.clone());
        register_keys(&bridge, store.clone());
        scoria::web_channels::register(&bridge, profile.clone(), store.clone());
        let live = Arc::new(scoria::web_live::LiveWebServices::new(
            profile.clone(),
            store.clone(),
            profile.clone(),
        ));
        scoria::web_live::register_live_channels(&bridge, live);
        let shim = Arc::new(move || provider_shim_state(&store));
        let service = WebServer::new(scoria::web_server::web_root(), profile, bridge, shim);
        let mut error = String::new();
        if let Err(cause) = service.start_if_enabled() {
            error = cause.to_string();
        }
        Self {
            service: Some(Arc::new(service)),
            error,
        }
    }
}

impl Scoria {
    pub(super) fn toggle_web(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let Some(service) = self.web.service.clone() else {
            return;
        };
        let enabled = service.status()["enabled"].as_bool().unwrap_or(false);
        match service.set_enabled(!enabled) {
            Ok(_) => self.web.error.clear(),
            Err(error) => self.web.error = error.to_string(),
        }
        cx.notify();
    }

    pub(super) fn web_settings(&self, cx: &Context<Self>) -> AnyElement {
        let state = self
            .web
            .service
            .as_ref()
            .map(|service| service.status())
            .unwrap_or_else(
                || json!({"enabled": false, "running": false, "port": 8000, "address": null}),
            );
        let on = state["enabled"].as_bool().unwrap_or(false);
        let mut items = vec![
            self.switch_row(&self.t("settings.web"), "web", on, cx),
            self.hint(self.t("settings.web.hint")),
        ];
        if on && let Some(address) = state["address"].as_str() {
            items.push(self.hint(self.t("settings.web.address").replace("{address}", address)));
        }
        if !self.web.error.is_empty() {
            items.push(self.hint(self.web.error.clone()));
        }
        self.block(items)
    }
}
