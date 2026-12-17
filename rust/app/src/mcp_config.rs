//! Source-compatible MCP configuration parsing; parsing never starts a server.
#[cfg(test)]
mod tests;
use crate::{
    localization::{js_string, js_truthy},
    mcp::McpConfig,
    project_guide::javascript_space,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn string_or_empty(value: &Value) -> String {
    if js_truthy(value) {
        js_string(value)
    } else {
        String::new()
    }
}
fn trimmed(value: &Value) -> String {
    string_or_empty(value)
        .trim_matches(javascript_space)
        .to_owned()
}
fn first_truthy<'a>(values: &[&'a Value]) -> &'a Value {
    values
        .iter()
        .copied()
        .find(|value| js_truthy(value))
        .unwrap_or(&Value::Null)
}

pub fn parse_args(raw: &Value) -> Vec<String> {
    if let Some(values) = raw.as_array() {
        return values
            .iter()
            .map(js_string)
            .filter(|value| !value.is_empty())
            .collect();
    }
    let text = trimmed(raw);
    let mut characters = text.chars();
    let mut current = String::new();
    let mut quote = None;
    let mut output = Vec::new();
    while let Some(character) = characters.next() {
        if let Some(delimiter) = quote {
            if character == '\\' && delimiter == '"' {
                if let Some(next) = characters.next() {
                    current.push(next);
                } else {
                    current.push(character);
                }
            } else if character == delimiter {
                quote = None;
            } else {
                current.push(character);
            }
        } else if matches!(character, '"' | '\'') {
            quote = Some(character);
        } else if javascript_space(character) {
            if !current.is_empty() {
                output.push(std::mem::take(&mut current));
            }
        } else {
            current.push(character);
        }
    }
    if !current.is_empty() {
        output.push(current);
    }
    output
}

fn normalize_map(raw: &Value) -> BTreeMap<String, String> {
    raw.as_object()
        .map(ordered_entries)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(key, value)| {
            let key = key.trim_matches(javascript_space);
            // Assigning a string to Object.prototype.__proto__ creates no own property.
            (!key.is_empty() && key != "__proto__" && !value.is_null())
                .then(|| (key.to_owned(), js_string(value)))
        })
        .collect()
}

fn ordered_entries(object: &serde_json::Map<String, Value>) -> Vec<(&String, &Value)> {
    let index = |key: &str| {
        key.parse::<u32>()
            .ok()
            .filter(|value| *value < u32::MAX && value.to_string() == key)
    };
    let mut entries = object.iter().collect::<Vec<_>>();
    entries.sort_by(|(a, _), (b, _)| match (index(a), index(b)) {
        (Some(a), Some(b)) => a.cmp(&b),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    });
    entries
}

pub fn parse_map_lines(text: &str, separator: char) -> BTreeMap<String, String> {
    let mut output = BTreeMap::new();
    for line in text.split('\n') {
        let line = line.trim_matches(javascript_space);
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once(separator) else {
            continue;
        };
        let key = key.trim_matches(javascript_space);
        if !key.is_empty() && key != "__proto__" {
            output.insert(
                key.to_owned(),
                value.trim_matches(javascript_space).to_owned(),
            );
        }
    }
    output
}

fn command_basename(command: &str) -> String {
    #[cfg(windows)]
    let separator = |character| matches!(character, '/' | '\\');
    #[cfg(not(windows))]
    let separator = |character| character == '/';
    let command = command.trim_end_matches(separator);
    #[cfg(windows)]
    let command = if command.len() >= 2
        && command.as_bytes()[0].is_ascii_alphabetic()
        && command.as_bytes()[1] == b':'
    {
        &command[2..]
    } else {
        command
    };
    command
        .rsplit(separator)
        .next()
        .unwrap_or_default()
        .to_owned()
}

pub fn normalize(raw: &Value, fallback_id: Option<&str>) -> McpConfig {
    let command = trimmed(&raw["command"]);
    let url = trimmed(&raw["url"]);
    let transport = match raw["transport"].as_str() {
        Some(value @ ("stdio" | "http" | "sse" | "auto")) => value.to_owned(),
        _ if js_truthy(&raw["url"]) => "auto".into(),
        _ => "stdio".into(),
    };
    let mut name = trimmed(&raw["name"]);
    if name.is_empty() {
        name = if !url.is_empty() {
            reqwest::Url::parse(&url)
                .map(|url| url.host_str().unwrap_or_default().to_owned())
                .unwrap_or_else(|_| "MCP Server".into())
        } else {
            command_basename(if command.is_empty() {
                "MCP Server"
            } else {
                &command
            })
        };
    }
    let id = if js_truthy(&raw["id"]) {
        js_string(&raw["id"])
    } else if let Some(id) = fallback_id.filter(|value| !value.is_empty()) {
        id.to_owned()
    } else {
        uuid::Uuid::new_v4().to_string()
    };
    let mut disabled_tools = Vec::new();
    for value in raw["disabledTools"].as_array().into_iter().flatten() {
        let name = js_string(value);
        if !name.is_empty() && !disabled_tools.contains(&name) {
            disabled_tools.push(name);
        }
    }
    McpConfig {
        id,
        name,
        enabled: raw["enabled"] != false,
        trusted: false,
        transport,
        command,
        args: parse_args(&raw["args"]),
        env: normalize_map(&raw["env"]),
        cwd: trimmed(&raw["cwd"]),
        url,
        headers: normalize_map(&raw["headers"]),
        disabled_tools,
        source: string_or_empty(&raw["source"]),
    }
}

fn from_entry(name: &Value, config: &Value) -> Option<Value> {
    let url = trimmed(first_truthy(&[
        &config["url"],
        &config["serverUrl"],
        &config["httpUrl"],
    ]));
    let raw_command = &config["command"];
    let command = trimmed(
        raw_command
            .as_array()
            .and_then(|values| values.first())
            .unwrap_or(raw_command),
    );
    if url.is_empty() && command.is_empty() {
        return None;
    }
    let mut args = raw_command
        .as_array()
        .into_iter()
        .flatten()
        .skip(1)
        .map(js_string)
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    args.extend(parse_args(&config["args"]));
    let transport = if config["type"] == "stdio" || (url.is_empty() && !command.is_empty()) {
        "stdio"
    } else if config["type"] == "sse" {
        "sse"
    } else if config["type"] == "streamable-http" || config["type"] == "http" {
        "http"
    } else {
        "auto"
    };
    let name = trimmed(name);
    Some(json!({
        "name":if name.is_empty() {"MCP Server"} else {&name},
        "enabled":config["disabled"]!=true && config["enabled"]!=false,
        "transport":transport,"command":command,"args":args,
        "env":normalize_map(first_truthy(&[&config["env"],&config["environment"]])),
        "cwd":trimmed(&config["cwd"]),"url":url,"headers":normalize_map(&config["headers"]),"source":"json"
    }))
}

pub fn parse_import_json(text: &str) -> Result<Vec<Value>> {
    let data: Value = serde_json::from_str(text.trim_matches(javascript_space))?;
    let map = first_truthy(&[&data["mcpServers"], &data["servers"], &data["mcp"]]);
    let mut entries = Vec::new();
    if let Some(map) = map.as_object() {
        for (name, config) in ordered_entries(map) {
            if (config.is_object() || config.is_array())
                && let Some(entry) = from_entry(&json!(name), config)
            {
                entries.push(entry);
            }
        }
    } else if let Some(array) = data.as_array() {
        for config in array {
            if (config.is_object() || config.is_array())
                && let Some(entry) = from_entry(
                    first_truthy(&[&config["name"], &json!("MCP Server")]),
                    config,
                )
            {
                entries.push(entry);
            }
        }
    } else if data.is_object()
        && let Some(entry) = from_entry(first_truthy(&[&data["name"], &json!("MCP Server")]), &data)
    {
        entries.push(entry);
    }
    Ok(entries)
}
