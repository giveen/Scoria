//! Source MCP settings projections and explicit, read-only configuration discovery.
use super::McpConfig;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs::OpenOptions,
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub const DISCOVERY_FILES: [(&str, &str); 6] = [
    ("Antigravity", ".gemini/antigravity/mcp_config.json"),
    ("Gemini CLI", ".gemini/settings.json"),
    ("Claude", ".claude.json"),
    ("Cursor", ".cursor/mcp.json"),
    ("OpenCode", ".config/opencode/opencode.json"),
    ("VS Code", ".vscode/mcp.json"),
];

/// Match the original SDK's McpError.message without parsing dependency Display strings.
pub fn failure_text(error: &anyhow::Error) -> String {
    let data = match error.downcast_ref::<rmcp::service::ClientInitializeError>() {
        Some(rmcp::service::ClientInitializeError::JsonRpcError(data)) => Some(data),
        _ => match error.downcast_ref::<rmcp::service::ServiceError>() {
            Some(rmcp::service::ServiceError::McpError(data)) => Some(data),
            _ => None,
        },
    };
    data.map(|data| format!("MCP error {}: {}", data.code.0, data.message))
        .unwrap_or_else(|| error.to_string())
}

/// A projection only: secrets remain in the retained configuration, never in captions.
pub fn card(config: &McpConfig, runtime: &Value) -> Value {
    let tools = runtime["tools"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let count = |key: &str| runtime[key].as_array().map_or(0, Vec::len);
    let active = runtime["activeTransport"]
        .as_str()
        .filter(|s| !s.is_empty());
    let version = &runtime["serverInfo"]["version"];
    json!({
        "target":if config.transport=="stdio" {std::iter::once(config.command.as_str()).chain(config.args.iter().map(String::as_str)).filter(|s|!s.is_empty()).collect::<Vec<_>>().join(" ")} else {config.url.clone()},
        "transport":active.unwrap_or(if config.transport=="auto" {"http"} else {&config.transport}),
        "version":if crate::js_value::truthy(version){format!("v{}",crate::js_value::string(version))}else{String::new()},
        "tools":tools.len(),"enabledTools":tools.iter().filter(|tool|!config.disabled_tools.iter().any(|name|tool["name"].as_str()==Some(name))).count(),
        "resources":count("resources"),"prompts":count("prompts")
    })
}

pub fn discovered(data: &Value, source: &str, existing: &[McpConfig]) -> Vec<Value> {
    // The original discovery accepts only one of these map properties, not a bare server.
    let selected = [&data["mcpServers"], &data["servers"], &data["mcp"]]
        .into_iter()
        .find(|v| crate::js_value::truthy(v));
    let Some(selected) = selected else {
        return vec![];
    };
    let data = if let Some(values) = selected.as_array() {
        json!({"mcpServers":values.iter().enumerate().map(|(i,v)|(i.to_string(),v.clone())).collect::<serde_json::Map<String,Value>>()})
    } else {
        json!({"mcpServers":selected})
    };
    crate::mcp_config::parse_import_json(&data.to_string())
        .unwrap_or_default()
        .into_iter()
        .map(|mut item| {
            item["source"] = json!(source);
            let name = item["name"].as_str().unwrap_or("").to_lowercase();
            let target = item["command"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| item["url"].as_str().unwrap_or(""));
            item["alreadyAdded"] = json!(existing.iter().any(|config| config.name.to_lowercase()
                == name
                && (if config.command.is_empty() {
                    &config.url
                } else {
                    &config.command
                }) == target));
            item
        })
        .collect()
}

/// Called only after the user opens Discover, on an owned worker with a private fixture home in tests.
pub fn discover(home: &Path, existing: &[McpConfig], cancel: &AtomicBool) -> Result<Vec<Value>> {
    const LIMIT: u64 = 1024 * 1024;
    let mut found = vec![];
    for (source, path) in DISCOVERY_FILES {
        ensure!(!cancel.load(Ordering::Acquire), "MCP discovery cancelled");
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.custom_flags(nix::libc::O_NONBLOCK);
        }
        let Ok(file) = options.open(home.join(path)) else {
            continue;
        };
        if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
            continue;
        }
        let mut raw = vec![];
        let read = file.take(LIMIT + 1).read_to_end(&mut raw);
        ensure!(!cancel.load(Ordering::Acquire), "MCP discovery cancelled");
        ensure!(
            raw.len() as u64 <= LIMIT,
            "MCP discovery configuration exceeds 1 MiB"
        );
        if read.is_err() {
            continue;
        }
        // fs.readFile(path,'utf8') in the original replaces invalid UTF-8 bytes.
        let Ok(data) = serde_json::from_str(&String::from_utf8_lossy(&raw)) else {
            continue;
        };
        found.extend(discovered(&data, source, existing));
    }
    Ok(found)
}
