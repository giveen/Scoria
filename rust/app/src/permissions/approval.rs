//! The source ASK exception keys. These are chat-local grants, never a mode change.
use super::*;
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub key: String,
    /// Translation key for the exact scope shown beside Always Allow.
    pub hint: String,
}
fn compact(value: &Value) -> String {
    match value {
        Value::Number(_) => js_string(value),
        Value::Array(values) => format!(
            "[{}]",
            values.iter().map(compact).collect::<Vec<_>>().join(",")
        ),
        Value::Object(values) => format!(
            "{{{}}}",
            values
                .iter()
                .map(|(key, value)| format!(
                    "{}:{}",
                    serde_json::to_string(key).expect("JSON string"),
                    compact(value)
                ))
                .collect::<Vec<_>>()
                .join(",")
        ),
        _ => value.to_string(),
    }
}
fn path_scope(platform: Platform, cwd: &str, path: &Value) -> Option<String> {
    let full = resolve(platform, cwd, path)?;
    if full.is_empty() {
        return None;
    }
    let normalized = norm(platform, &full);
    let floor = if platform == Platform::Windows && full.starts_with("\\\\") {
        4
    } else {
        1
    };
    let mut parts = Vec::new();
    for part in normalized.split(platform.sep()) {
        if part == ".." {
            if parts.len() > floor {
                parts.pop();
            }
        } else if part != "." {
            parts.push(part);
        }
    }
    Some(parts.join(&platform.sep().to_string()))
}
pub fn rule(platform: Platform, name: &str, args: &Value, cwd: &str) -> Option<Rule> {
    let make = |scope: String, hint: &str| Rule {
        key: compact(&json!([name, scope])),
        hint: format!("approve.always.{hint}"),
    };
    let folder = path_scope(platform, cwd, &json!(cwd));
    let exact = |value: &Value| {
        let scope = compact(&json!([folder, value]));
        (scope.encode_utf16().count() <= 12_000).then(|| make(scope, "exact"))
    };
    if [
        "read_file",
        "list_files",
        "pdf_pages",
        "web_search",
        "fetch_url",
        "find_media",
        "show_pictures",
        "mcp_list_resources",
        "mcp_list_prompts",
    ]
    .contains(&name)
    {
        return Some(make(String::new(), "kind"));
    }
    if matches!(name, "mcp_read_resource" | "mcp_get_prompt") || name.starts_with("mcp__") {
        return Some(make(String::new(), "mcp"));
    }
    if name == platform.shell() {
        return args["command"]
            .as_str()
            .filter(|s| !s.trim_matches(whitespace).is_empty())
            .and_then(|_| exact(&args["command"]));
    }
    match name {
        "git" if args["args"].is_array() || args["args"].is_string() => exact(&args["args"]),
        "write_file" | "edit_file" => {
            let full = path_scope(platform, cwd, &args["path"])?;
            let project = folder.as_ref().is_some_and(|folder| {
                full == *folder || full.starts_with(&format!("{folder}{}", platform.sep()))
            });
            Some(make(
                compact(&json!([folder, if project { "project" } else { &full }])),
                if project { "files" } else { "file" },
            ))
        }
        _ => None,
    }
}
fn or_string(value: &Value, fallback: &str) -> String {
    if js_truthy(value) {
        js_string(value)
    } else {
        fallback.into()
    }
}
fn relative(platform: Platform, cwd: &str, path: &Value) -> String {
    let raw = if path.is_null() {
        ".".into()
    } else {
        js_string(path)
    };
    let raw = raw.trim_matches(whitespace);
    let raw = if raw.is_empty() { "." } else { raw };
    let absolute = if platform == Platform::Windows {
        source_regex(r"^[a-zA-Z]:[\\/]", "").is_match(raw) || raw.starts_with("\\\\")
    } else {
        raw.starts_with('/')
    };
    if !absolute {
        return if raw.starts_with("./") || (platform == Platform::Windows && raw.starts_with(".\\"))
        {
            raw[2..].into()
        } else {
            raw.into()
        };
    }
    if inside(platform, cwd, &json!(raw)) {
        let offset = norm(platform, cwd).chars().count();
        let rest = raw.chars().skip(offset).collect::<String>();
        let rest = rest.trim_start_matches(['\\', '/']);
        if rest.is_empty() {
            ".".into()
        } else {
            rest.into()
        }
    } else {
        raw.into()
    }
}
pub fn purpose(args: &Value) -> Option<&str> {
    args["description"]
        .as_str()
        .map(|s| s.trim_matches(whitespace))
        .filter(|s| !s.is_empty())
}
/// App-derived effect and places; the model's optional description supplies only the headline.
pub fn describe(
    platform: Platform,
    name: &str,
    args: &Value,
    cwd: &str,
    meta: Option<&Value>,
) -> Value {
    use super::command_description::{command_effect, command_places, git_effect, place};
    let purpose = purpose(args).unwrap_or("");
    let title = |fallback: &str| {
        if purpose.is_empty() {
            fallback.to_owned()
        } else {
            purpose.into()
        }
    };
    let path = or_string(&args["path"], "");
    let label = path
        .split(['\\', '/'])
        .rfind(|s| !s.is_empty())
        .unwrap_or(&path);
    let file = json!({"kind":"file","label":label,"title":relative(platform,cwd,&json!(or_string(&args["path"],".")))});
    if name == platform.shell() {
        let code = or_string(&args["command"], "");
        return json!({"kind":"command","title":title("approve.command"),"effect":command_effect(platform,&code),"badge":true,"places":command_places(platform,&code,cwd),"code":code,"reveal":"command"});
    }
    match name {
        "git" => {
            let code = git_args(&args["args"])
                .iter()
                .map(|arg| {
                    let s = js_string(arg);
                    if s.chars().any(whitespace) {
                        format!("\"{s}\"")
                    } else if arg.is_null() {
                        String::new()
                    } else {
                        s
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            json!({"kind":"command","title":title("approve.git"),"effect":git_effect(&args["args"]),"badge":true,"places":[],"code":format!("git {code}"),"reveal":"command"})
        }
        "write_file" => {
            json!({"kind":"file","title":title("approve.write"),"effect":"change","places":[file],"added":or_string(&args["content"],""),"reveal":"content"})
        }
        "edit_file" => {
            json!({"kind":"file","title":title("approve.edit"),"effect":"change","places":[file],"removed":or_string(&args["old_string"],""),"added":or_string(&args["new_string"],""),"reveal":"changes"})
        }
        "read_file" => {
            json!({"kind":"file","title":"approve.read","effect":"read","places":[file]})
        }
        "list_files" => {
            json!({"kind":"file","title":"approve.list","effect":"read","places":[place(platform,&or_string(&args["path"],"."),cwd)]})
        }
        "mcp_list_resources" | "mcp_read_resource" | "mcp_list_prompts" | "mcp_get_prompt" => {
            json!({"kind":"command","title":name.trim_start_matches("mcp_").replace('_'," "),"effect":"read","badge":true,"places":[],"code":serde_json::to_string_pretty(args).expect("JSON arguments"),"reveal":"command"})
        }
        name if name.starts_with("mcp__") => {
            let effect = if meta.is_some_and(|m| js_truthy(&m["annotations"]["readOnlyHint"])) {
                "read"
            } else if meta.is_some_and(|m| js_truthy(&m["annotations"]["destructiveHint"])) {
                "delete"
            } else {
                "run"
            };
            let title = meta.map_or_else(
                || name.into(),
                |m| {
                    format!(
                        "{}: {}",
                        m.get("serverName")
                            .map_or_else(|| "undefined".into(), js_string),
                        if js_truthy(&m["title"]) {
                            js_string(&m["title"])
                        } else {
                            m.get("name").map_or_else(|| "undefined".into(), js_string)
                        }
                    )
                },
            );
            json!({"kind":"command","title":title,"effect":effect,"badge":true,"places":[],"code":serde_json::to_string_pretty(args).expect("JSON arguments"),"reveal":"command"})
        }
        _ => {
            json!({"kind":"command","title":name,"effect":"run","places":[],"code":compact(args),"reveal":"command"})
        }
    }
}
