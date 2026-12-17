//! Tool aliases, rewritten inputs and facts from the original page-side Rules helpers.
//! A path mapper annotates facts; it never grants permission or bypasses tool guards.
use crate::{
    js_value::{self, string, truthy},
    permissions::Mode,
};
use regex::Regex;
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, sync::LazyLock};

fn shell(name: &str) -> bool {
    matches!(name, "run_powershell" | "run_bash" | "run_zsh")
}
fn string_or_empty(value: Option<&Value>) -> String {
    value
        .filter(|value| truthy(value))
        .map(string)
        .unwrap_or_default()
}
fn coalesce(value: Option<&Value>) -> String {
    value
        .filter(|value| !value.is_null())
        .map(string)
        .unwrap_or_default()
}
fn space(ch: char) -> bool {
    let mut buf = [0; 4];
    js_value::trim(ch.encode_utf8(&mut buf)).is_empty()
}
pub(super) fn spread(value: &Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map.clone(),
        Value::Array(values) => values
            .iter()
            .enumerate()
            .map(|(index, value)| (index.to_string(), value.clone()))
            .collect(),
        Value::String(text) => text
            .encode_utf16()
            .enumerate()
            .map(|(index, unit)| (index.to_string(), json!(String::from_utf16_lossy(&[unit]))))
            .collect(),
        _ => Map::new(),
    }
}
fn assign(map: &mut Map<String, Value>, name: &str, value: Option<Value>) {
    if let Some(value) = value {
        map.insert(name.into(), value);
    } else {
        map.remove(name);
    }
}
/// The default Source path mapper. `None` means undefined, not JSON null.
pub fn identity_place(value: Option<&Value>) -> Option<Value> {
    value.cloned()
}

pub fn as_claude(
    name: &str,
    args: &Value,
    mut place: impl FnMut(Option<&Value>) -> Option<Value>,
) -> Value {
    let mut input = Map::new();
    let tool = if shell(name) {
        input.insert(
            "command".into(),
            json!(string_or_empty(args.get("command"))),
        );
        input.insert(
            "description".into(),
            json!(string_or_empty(args.get("description"))),
        );
        if let Some(value) = args.get("timeout").filter(|value| truthy(value)) {
            input.insert(
                "timeout".into(),
                json!(js_value::numeric(Some(value)).unwrap_or(f64::NAN) * 1000.),
            );
        }
        if name == "run_powershell" {
            "PowerShell"
        } else {
            "Bash"
        }
        .to_owned()
    } else {
        match name {
            "git" => {
                let mut parts = vec!["git".to_owned()];
                if let Some(args) = args.get("args").and_then(Value::as_array) {
                    parts.extend(args.iter().map(|part| {
                        let text = string(part);
                        if text.chars().any(space) {
                            js_value::json_stringify(part)
                        } else if part.is_null() {
                            String::new()
                        } else {
                            text
                        }
                    }));
                }
                input.insert("command".into(), json!(parts.join(" ")));
                input.insert(
                    "description".into(),
                    json!(string_or_empty(args.get("description"))),
                );
                "Bash".into()
            }
            "read_file" => {
                assign(&mut input, "file_path", place(args.get("path")));
                for key in ["offset", "limit"] {
                    if let Some(value) = args.get(key).filter(|value| truthy(value)) {
                        input.insert(key.into(), value.clone());
                    }
                }
                "Read".into()
            }
            "write_file" => {
                assign(&mut input, "file_path", place(args.get("path")));
                input.insert("content".into(), json!(coalesce(args.get("content"))));
                "Write".into()
            }
            "edit_file" => {
                assign(&mut input, "file_path", place(args.get("path")));
                for key in ["old_string", "new_string"] {
                    input.insert(key.into(), json!(coalesce(args.get(key))));
                }
                input.insert(
                    "replace_all".into(),
                    json!(args.get("replace_all").is_some_and(truthy)),
                );
                "Edit".into()
            }
            "list_files" => {
                input.insert("pattern".into(), json!("**/*"));
                let fallback = json!(".");
                assign(
                    &mut input,
                    "path",
                    place(
                        args.get("path")
                            .filter(|value| truthy(value))
                            .or(Some(&fallback)),
                    ),
                );
                "Glob".into()
            }
            "web_search" => {
                input.insert("query".into(), json!(string_or_empty(args.get("query"))));
                "WebSearch".into()
            }
            "fetch_url" => {
                input.insert("url".into(), json!(string_or_empty(args.get("url"))));
                input.insert("prompt".into(), json!(""));
                "WebFetch".into()
            }
            "ask_user" => {
                input.insert(
                    "questions".into(),
                    args.get("questions")
                        .filter(|value| truthy(value))
                        .cloned()
                        .unwrap_or(json!([])),
                );
                "AskUserQuestion".into()
            }
            "helper" => {
                input.insert(
                    "prompt".into(),
                    json!(string_or_empty(
                        args.get("task")
                            .filter(|value| truthy(value))
                            .or(args.get("prompt"))
                    )),
                );
                input.insert(
                    "description".into(),
                    json!(string_or_empty(
                        args.get("name")
                            .filter(|value| truthy(value))
                            .or(args.get("description"))
                    )),
                );
                input.insert(
                    "subagent_type".into(),
                    json!(
                        args.get("kind")
                            .filter(|value| truthy(value))
                            .map(string)
                            .unwrap_or("general-purpose".into())
                    ),
                );
                "Agent".into()
            }
            _ => {
                input = spread(args);
                if let Some(suffix) = name.strip_prefix("browser_") {
                    format!("mcp__browser__{suffix}")
                } else if matches!(name, "pdf_pages" | "video_frames") {
                    assign(&mut input, "file_path", place(args.get("path")));
                    "Read".into()
                } else {
                    name.into()
                }
            }
        }
    };
    json!({"tool_name":tool,"tool_input":input})
}

const WHITE: &str = r"\t\n\x0b\x0c\r \u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}";
static WORDS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r#""[^"]*"|[^{WHITE}]+"#)).expect("Source git words"));
static PATHS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(r#""((?:[A-Za-z]:|\\\\|~)[\\/][^"]*)"|'((?:[A-Za-z]:|\\\\|~)[\\/][^']*)'|((?:[A-Za-z]:|\\\\|~)[\\/][^{WHITE}"'`|;&<>]*)"#)).expect("Source command paths")
});

pub fn from_claude(name: &str, input: &Value, args: &Value) -> Value {
    if !input.is_object() && !input.is_array() {
        return args.clone();
    }
    let mut out = spread(args);
    if shell(name) {
        let command = input
            .get("command")
            .filter(|v| !v.is_null())
            .or_else(|| args.get("command").filter(|v| !v.is_null()));
        out.insert("command".into(), json!(coalesce(command)));
    } else if name == "git" {
        let command = string_or_empty(input.get("command"));
        let words = WORDS
            .find_iter(js_value::trim(&command))
            .map(|m| m.as_str())
            .collect::<Vec<_>>();
        if words.first() != Some(&"git") {
            return args.clone();
        }
        out.insert(
            "args".into(),
            json!(
                words[1..]
                    .iter()
                    .map(|word| {
                        if word.starts_with('"')
                            && word.ends_with('"')
                            && word.len() >= 2
                            && !word.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
                        {
                            word[1..word.len() - 1].to_owned()
                        } else {
                            (*word).to_owned()
                        }
                    })
                    .collect::<Vec<_>>()
            ),
        );
    } else if matches!(name, "write_file" | "edit_file" | "read_file") {
        if let Some(path) = input.get("file_path").filter(|v| truthy(v)) {
            out.insert("path".into(), path.clone());
        }
        let fields: &[&str] = match name {
            "write_file" => &["content"],
            "edit_file" => &["old_string", "new_string", "replace_all"],
            _ => &[],
        };
        for field in fields {
            if let Some(value) = input.get(*field) {
                out.insert((*field).into(), value.clone());
            }
        }
    } else if matches!(name, "web_search" | "fetch_url") {
        let field = if name == "web_search" { "query" } else { "url" };
        if let Some(value) = input.get(field).filter(|v| truthy(v)) {
            out.insert(field.into(), value.clone());
        }
    } else {
        out.extend(spread(input));
    }
    Value::Object(out)
}

pub fn paths_in(
    command: &Value,
    mut place: impl FnMut(Option<&Value>) -> Option<Value>,
) -> Vec<Option<Value>> {
    let text = if truthy(command) {
        string(command)
    } else {
        String::new()
    };
    PATHS
        .captures_iter(&text)
        .filter_map(|captures| (1..=3).find_map(|n| captures.get(n)))
        .map(|path| place(Some(&json!(path.as_str()))))
        .collect()
}
#[derive(Default, Clone, Copy)]
pub struct StepContext<'a> {
    pub cwd: &'a str,
    pub element: Option<&'a Value>,
    pub risky: bool,
}
pub fn step_facts(
    name: &str,
    args: &Value,
    context: StepContext<'_>,
    mut place: impl FnMut(Option<&Value>) -> Option<Value>,
) -> Value {
    let claude = as_claude(name, args, &mut place);
    let input = &claude["tool_input"];
    let mut facts = Map::from_iter([
        ("tool".into(), json!(name)),
        ("tool_name".into(), claude["tool_name"].clone()),
        ("tool_input".into(), input.clone()),
    ]);
    let mut paths = Vec::new();
    if matches!(claude["tool_name"].as_str(), Some("Bash" | "PowerShell"))
        && let Some(command) = input.get("command")
    {
        facts.insert("command".into(), command.clone());
    }
    if let Some(path) = input.get("file_path").filter(|v| truthy(v)) {
        facts.insert("path".into(), path.clone());
        paths.push(Some(path.clone()));
    }
    if claude["tool_name"] == "Glob"
        && let Some(path) = input.get("path").filter(|v| truthy(v))
    {
        paths.push(Some(path.clone()));
    }
    if let Some(command) = facts.get("command") {
        if !context.cwd.is_empty() {
            paths.push(Some(json!(context.cwd)));
        }
        paths.extend(paths_in(command, &mut place));
    }
    let browser = name.starts_with("browser_");
    let saved = if browser {
        args.get("path")
            .filter(|v| truthy(v))
            .or_else(|| args.get("save_to").filter(|v| truthy(v)))
    } else {
        args.get("save_to").filter(|v| truthy(v))
    };
    if let Some(saved) = saved {
        paths.push(place(Some(saved)));
    }
    let mut seen = BTreeSet::new();
    let paths = paths
        .into_iter()
        .flatten()
        .filter(truthy)
        .map(|path| string(&path))
        .filter(|path| seen.insert(path.clone()))
        .collect::<Vec<_>>();
    if !facts.get("path").is_some_and(truthy)
        && let Some(path) = paths.first()
    {
        facts.insert("path".into(), json!(path));
    }
    facts.insert("paths".into(), json!(paths));
    let url = input.get("url").filter(|v| truthy(v)).or_else(|| {
        if matches!(name, "browser_navigate" | "browser_tabs") {
            args.get("url").filter(|v| truthy(v))
        } else {
            None
        }
    });
    if let Some(url) = url {
        let text = string(url);
        facts.insert("url".into(), json!(text));
        facts.insert("site".into(), json!(site(&text)));
    }
    if let Some(query) = input.get("query").filter(|v| truthy(v)) {
        facts.insert("query".into(), json!(string(query)));
    }
    for field in ["content", "new_string"] {
        if let Some(content) = input.get(field) {
            facts.insert("content".into(), json!(string(content)));
        }
    }
    if let Some(element) = context.element.filter(|v| truthy(v)) {
        facts.insert("element".into(), element.clone());
    }
    facts.insert("risky".into(), json!(context.risky));
    Value::Object(facts)
}
fn site(text: &str) -> String {
    let prefix = text.bytes().take_while(u8::is_ascii_alphabetic).count();
    let url = if prefix > 0 && text.as_bytes().get(prefix) == Some(&b':') {
        text.into()
    } else {
        format!("https://{text}")
    };
    let Ok(url) = reqwest::Url::parse(&url) else {
        return String::new();
    };
    let mut host = url.host_str().unwrap_or_default().to_owned();
    if let Some(port) = url.port() {
        host.push_str(&format!(":{port}"));
    }
    host.strip_prefix("www.").unwrap_or(&host).to_owned()
}
#[derive(Default, Clone, Copy)]
pub struct HookContext<'a> {
    pub chat: &'a str,
    pub cwd: &'a str,
    pub mode: Mode,
    pub effort: Option<&'a Value>,
    pub agent: Option<&'a Value>,
}
pub fn input_of(event: &str, facts: &Value, context: HookContext<'_>) -> Value {
    let permission = match context.mode {
        Mode::Ask => "default",
        Mode::Auto => "acceptEdits",
        Mode::Full => "bypassPermissions",
    };
    let mut base = Map::from_iter([
        ("session_id".into(), json!(context.chat)),
        ("transcript_path".into(), json!("")),
        ("cwd".into(), json!(context.cwd)),
        ("permission_mode".into(), json!(permission)),
        ("hook_event_name".into(), json!(event)),
    ]);
    if let Some(level) = context.effort.filter(|v| truthy(v)) {
        base.insert("effort".into(), json!({"level":level}));
    }
    if let Some(agent) = context.agent.filter(|v| truthy(v)) {
        assign(&mut base, "agent_id", agent.get("id").cloned());
        assign(&mut base, "agent_type", agent.get("type").cloned());
    }
    let mut own = facts.get("extra").map(spread).unwrap_or_default();
    if super::schema::event(event).is_some_and(|event| event["matcher"] == "tool") {
        for field in ["tool_name", "tool_input"] {
            assign(&mut own, field, facts.get(field).cloned());
        }
        if let Some(id) = facts.get("tool_use_id").filter(|v| truthy(v)) {
            own.insert("tool_use_id".into(), id.clone());
        }
    }
    base.extend(own);
    let mut ghost = Map::new();
    if let Some(tool) = facts.get("tool").filter(|v| truthy(v)) {
        ghost.insert("tool".into(), tool.clone());
    }
    if !context.chat.is_empty() {
        ghost.insert("chat".into(), json!(context.chat));
    }
    if !context.cwd.is_empty() {
        ghost.insert("folder".into(), json!(context.cwd));
    }
    base.insert("openghost".into(), Value::Object(ghost));
    Value::Object(base)
}
