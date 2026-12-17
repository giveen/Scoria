//! Public diagnostic facts. Never includes credentials or conversation content.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const LINKS: [(&str, &str); 4] = [
    ("releases", "https://github.com/giveen/Scoria/releases"),
    ("source", "https://github.com/giveen/Scoria"),
    ("report", "https://github.com/giveen/Scoria/issues/new"),
    ("sponsor", "https://github.com/sponsors/ANDRETRIPOL"),
];
pub const ENGINE: &str = "GPUI 0.3.0 · Rust · Native GPU renderer";

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Info {
    pub version: String,
    pub platform: String,
    pub arch: String,
    pub system: String,
}

impl Info {
    pub fn current() -> Self {
        let platform = match std::env::consts::OS {
            "windows" => "win32",
            "macos" => "darwin",
            other => other,
        };
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            "x86" => "ia32",
            other => other,
        };
        #[cfg(target_os = "windows")]
        let system = {
            let version = windows_version::OsVersion::current();
            format!("{}.{}.{}", version.major, version.minor, version.build)
        };
        #[cfg(target_os = "macos")]
        let system = sysinfo::System::os_version().unwrap_or_default();
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let system = sysinfo::System::kernel_version().unwrap_or_default();
        Self {
            version: env!("CARGO_PKG_VERSION").into(),
            platform: platform.into(),
            arch: arch.into(),
            system,
        }
    }
    pub fn system_name(&self) -> String {
        match self.platform.as_str() {
            "win32" => {
                let mut parts = self.system.split('.');
                let major = crate::js_value::numeric(Some(&Value::String(
                    parts.next().unwrap_or_default().into(),
                )));
                let build = parts
                    .nth(1)
                    .and_then(|part| crate::js_value::numeric(Some(&Value::String(part.into()))));
                let label = if major == Some(10.) && build.is_some_and(|build| build >= 22000.) {
                    "11".into()
                } else {
                    major.map_or_else(|| "NaN".into(), |major| major.to_string())
                };
                format!("Windows {label}")
            }
            "darwin" => "macOS".into(),
            "linux" => "Linux".into(),
            other => other.into(),
        }
    }
    pub fn system_fact(&self) -> String {
        [self.system_name(), self.system.clone(), self.arch.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }
    pub fn details(&self, language: &str, basalt: Option<&Value>, servers: &[Value]) -> String {
        let mut lines = vec![
            format!("Scoria {} beta", self.version),
            format!("{} ({}, {})", self.system_name(), self.system, self.arch),
            ENGINE.into(),
            format!("Language: {language}"),
        ];
        if let Some(status) = basalt
            && crate::js_value::truthy(&status["state"])
        {
            let state = crate::js_value::string(&status["state"]);
            let address = &status["address"];
            let address = if crate::js_value::truthy(address) {
                format!(" ({})", crate::js_value::string(address))
            } else {
                String::new()
            };
            lines.push(format!("Basalt: {state}{address}"));
        }
        // A malformed list makes the original optional MCP block fail as a whole.
        if !servers.is_empty() && servers.iter().all(|server| !server.is_null()) {
            let connected = servers
                .iter()
                .filter(|server| server["status"] == "connected")
                .count();
            lines.push(format!(
                "MCP servers: {connected}/{} connected",
                servers.len()
            ));
        }
        lines.join("\n")
    }
}
