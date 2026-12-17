//! Pure source permission heuristics. Execution still applies its independent path/privacy guards.
pub mod approval;
mod command_description;
pub mod store;
use crate::localization::{js_string, js_truthy};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicU8, Ordering},
    },
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Ask,
    Auto,
    Full,
}
impl Mode {
    pub fn saved(value: &str) -> Self {
        match value {
            "auto" => Self::Auto,
            "full" => Self::Full,
            _ => Self::Ask,
        }
    }
}
/// Application-owned live state. A model/tool argument cannot replace this handle.
#[derive(Clone, Default)]
pub struct ModeHandle(Arc<AtomicU8>);
impl ModeHandle {
    pub fn same_owner(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub fn new(mode: Mode) -> Self {
        let handle = Self::default();
        handle.set(mode);
        handle
    }
    pub fn get(&self) -> Mode {
        match self.0.load(Ordering::Acquire) {
            1 => Mode::Auto,
            2 => Mode::Full,
            _ => Mode::Ask,
        }
    }
    pub fn set(&self, mode: Mode) {
        self.0.store(
            match mode {
                Mode::Ask => 0,
                Mode::Auto => 1,
                Mode::Full => 2,
            },
            Ordering::Release,
        );
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Mac,
    Windows,
}
impl Platform {
    pub fn from_source(value: &str) -> Self {
        match value {
            "linux" => Self::Linux,
            "darwin" => Self::Mac,
            _ => Self::Windows,
        }
    }
    pub fn native() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Mac
        } else {
            Self::Linux
        }
    }
    fn key(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Mac => "darwin",
            Self::Windows => "win32",
        }
    }
    fn sep(self) -> char {
        if self == Self::Windows { '\\' } else { '/' }
    }
    fn shell(self) -> &'static str {
        match self {
            Self::Linux => "run_bash",
            Self::Mac => "run_zsh",
            Self::Windows => "run_powershell",
        }
    }
}
const SPACE: &str =
    r"\x09-\x0d\x20\u{a0}\u{1680}\u{2000}-\u{200a}\u{2028}\u{2029}\u{202f}\u{205f}\u{3000}\u{feff}";
fn whitespace(c: char) -> bool {
    matches!(c,'\u{9}'..='\u{d}'|' '|'\u{a0}'|'\u{1680}'|'\u{2000}'..='\u{200a}'|'\u{2028}'|'\u{2029}'|'\u{202f}'|'\u{205f}'|'\u{3000}'|'\u{feff}')
}
/// Preserve JavaScript's ASCII word boundaries and non-Unicode /i casing while
/// retaining JavaScript whitespace in regex character classes and absolute paths.
fn source_regex(source: &str, flags: &str) -> Regex {
    let mut pattern = String::new();
    let mut chars = source.chars();
    let mut class = false;
    let insensitive = flags.contains('i');
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('b') if !class => pattern.push_str(r"(?-u:\b)"),
                Some('w') => {
                    if class {
                        pattern.push_str("A-Za-z0-9_")
                    } else {
                        pattern.push_str("[A-Za-z0-9_]")
                    }
                }
                Some('d') => {
                    if class {
                        pattern.push_str("0-9")
                    } else {
                        pattern.push_str("[0-9]")
                    }
                }
                Some('s') => {
                    if !class {
                        pattern.push('[');
                    }
                    pattern.push_str(SPACE);
                    if !class {
                        pattern.push(']');
                    }
                }
                Some('S') if !class => {
                    pattern.push_str("[^");
                    pattern.push_str(SPACE);
                    pattern.push(']');
                }
                Some(c) => {
                    pattern.push('\\');
                    pattern.push(c);
                }
                None => pattern.push('\\'),
            }
        } else {
            if c == '[' {
                class = true;
            } else if c == ']' {
                class = false;
            }
            if insensitive && c.is_ascii_alphabetic() {
                if !class {
                    pattern.push('[');
                }
                pattern.push(c.to_ascii_lowercase());
                pattern.push(c.to_ascii_uppercase());
                if !class {
                    pattern.push(']');
                }
            } else {
                pattern.push(c);
            }
        }
    }
    Regex::new(&pattern)
        .unwrap_or_else(|error| panic!("recorded source permission regex {source}: {error}"))
}
struct Patterns {
    risk: Vec<Regex>,
    outside: Vec<Regex>,
    absolute: Regex,
}
static PATTERNS: LazyLock<BTreeMap<String, Patterns>> = LazyLock::new(|| {
    let data: Value = serde_json::from_str(include_str!("permissions/patterns.json"))
        .expect("recorded source permission regexes");
    data.as_object()
        .expect("platform patterns")
        .iter()
        .map(|(platform, value)| {
            let regex = |value: &Value| {
                source_regex(
                    value["source"].as_str().expect("regex source"),
                    value["flags"].as_str().expect("regex flags"),
                )
            };
            (
                platform.clone(),
                Patterns {
                    risk: value["risk"]
                        .as_array()
                        .expect("risk list")
                        .iter()
                        .map(regex)
                        .collect(),
                    outside: value["outside"]
                        .as_array()
                        .expect("outside list")
                        .iter()
                        .map(regex)
                        .collect(),
                    absolute: regex(&value["absolute"]),
                },
            )
        })
        .collect()
});
fn norm(platform: Platform, path: &str) -> String {
    if platform == Platform::Windows {
        path.replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    } else {
        path.replace('\\', "/").trim_end_matches('/').to_owned()
    }
}
pub fn resolve(platform: Platform, cwd: &str, path: &Value) -> Option<String> {
    let raw = if path.is_null() {
        ".".into()
    } else {
        js_string(path)
    };
    let raw = raw.trim_matches(whitespace);
    let raw = if raw.is_empty() { "." } else { raw };
    let home = raw == "~"
        || raw.strip_prefix('~').is_some_and(|p| {
            p.starts_with('/') || (platform == Platform::Windows && p.starts_with('\\'))
        });
    if home {
        return None;
    }
    let absolute = if platform == Platform::Windows {
        let bytes = raw.as_bytes();
        (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'/' | b'\\'))
            || raw.starts_with("\\\\")
    } else {
        raw.starts_with('/')
    };
    let mut parts: Vec<String> = if absolute {
        Vec::new()
    } else {
        norm(platform, cwd)
            .split(platform.sep())
            .map(str::to_owned)
            .collect()
    };
    for part in raw.split(|c| c == '/' || (platform == Platform::Windows && c == '\\')) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            if parts.len() > usize::from(!absolute) && parts.last().is_some_and(|p| !p.is_empty()) {
                parts.pop();
            }
        } else {
            parts.push(if platform == Platform::Windows {
                part.to_lowercase()
            } else {
                part.to_owned()
            });
        }
    }
    let path = parts.join(&platform.sep().to_string());
    Some(if absolute && platform != Platform::Windows {
        format!("/{path}")
    } else {
        path
    })
}
pub fn inside(platform: Platform, cwd: &str, path: &Value) -> bool {
    let Some(full) = resolve(platform, cwd, path) else {
        return false;
    };
    if full.is_empty() || cwd.is_empty() {
        return false;
    }
    let root = norm(platform, cwd);
    let full = norm(platform, &full);
    full == root || full.starts_with(&format!("{root}{}", platform.sep()))
}
fn git_args(args: &Value) -> Vec<Value> {
    let mut args = if let Some(text) = args.as_str() {
        text.split(whitespace)
            .filter(|s| !s.is_empty())
            .map(|s| Value::String(s.into()))
            .collect()
    } else {
        args.as_array().cloned().unwrap_or_default()
    };
    if args.first().and_then(Value::as_str) == Some("git") {
        args.remove(0);
    }
    args
}
pub fn read_only_git(args: &Value) -> bool {
    let args = git_args(args);
    let command = args.first().and_then(Value::as_str).unwrap_or("");
    let rest = args.get(1..).unwrap_or_default();
    if rest.iter().any(|arg| {
        let arg = js_string(arg);
        [
            "--open-files-in-pager",
            "--output",
            "--ext-diff",
            "--textconv",
            "--no-index",
        ]
        .iter()
        .any(|flag| arg.starts_with(flag))
            || (arg
                .strip_prefix("-O")
                .and_then(|s| s.chars().next())
                .is_some_and(|c| !matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')))
    }) {
        return false;
    }
    if [
        "status",
        "log",
        "diff",
        "show",
        "rev-parse",
        "ls-files",
        "blame",
        "shortlog",
        "describe",
        "grep",
        "help",
        "version",
    ]
    .contains(&command)
    {
        return true;
    }
    if command == "stash" {
        return rest
            .first()
            .and_then(Value::as_str)
            .is_some_and(|s| matches!(s, "list" | "show"));
    }
    let allowed: &[&str] = match command {
        "branch" => &[
            "-a",
            "-r",
            "-v",
            "-vv",
            "--list",
            "--all",
            "--show-current",
            "--no-color",
        ],
        "remote" => &["-v", "--verbose"],
        "tag" => &["-l", "--list"],
        _ => return false,
    };
    rest.iter()
        .all(|arg| allowed.contains(&js_string(arg).as_str()))
}
pub fn risky_git(args: &Value) -> bool {
    let parsed = git_args(args);
    let raw = args.as_array().unwrap_or(&parsed);
    if raw.first().and_then(Value::as_str) == Some("-c")
        || parsed.first().and_then(Value::as_str) == Some("-c")
    {
        return true;
    }
    let command = parsed
        .first()
        .filter(|v| js_truthy(v))
        .map(js_string)
        .unwrap_or_default();
    let rest = parsed.get(1..).unwrap_or_default();
    let has = |flags: &[&str]| {
        rest.iter()
            .any(|v| v.as_str().is_some_and(|s| flags.contains(&s)))
    };
    match command.as_str() {
        "push" | "pull" | "clean" | "rebase" | "filter-branch" | "filter-repo" | "gc" | "prune"
        | "update-ref" | "reflog" | "restore" => true,
        "reset" => has(&["--hard", "--merge"]),
        "checkout" => has(&["--", "-f", "--force", "."]),
        "branch" => has(&["-D", "--delete", "-d", "--force", "-f", "-M"]),
        "stash" => rest
            .first()
            .and_then(Value::as_str)
            .is_some_and(|s| matches!(s, "drop" | "clear")),
        "tag" => has(&["-d", "--delete", "-f", "--force"]),
        _ => has(&["--force", "-f"]),
    }
}
pub fn risky_shell(platform: Platform, command: &Value, cwd: &str) -> bool {
    let text = if js_truthy(command) {
        js_string(command)
    } else {
        String::new()
    };
    let patterns = &PATTERNS[platform.key()];
    patterns
        .risk
        .iter()
        .chain(&patterns.outside)
        .any(|re| re.is_match(&text))
        || patterns
            .absolute
            .captures_iter(&text)
            .any(|m| !inside(platform, cwd, &Value::String(m[1].to_owned())))
}
/// Only discovery-owned annotations may be supplied; tool-call arguments are not metadata.
pub fn needs_approval(
    platform: Platform,
    mode: Mode,
    name: &str,
    args: &Value,
    cwd: &str,
    annotations: Option<&Value>,
) -> bool {
    if mode == Mode::Full {
        return false;
    }
    let ask = mode != Mode::Auto;
    if [
        "mcp_list_resources",
        "mcp_read_resource",
        "mcp_list_prompts",
        "mcp_get_prompt",
    ]
    .contains(&name)
    {
        return ask;
    }
    if name.starts_with("mcp__") {
        return ask
            || annotations
                .is_none_or(|a| a["readOnlyHint"] != true || a["destructiveHint"] != false);
    }
    match name {
        "read_file" | "list_files" => {
            ask && !inside(
                platform,
                cwd,
                if js_truthy(&args["path"]) {
                    &args["path"]
                } else {
                    &Value::Null
                },
            )
        }
        "write_file" | "edit_file" => ask || !inside(platform, cwd, &args["path"]),
        "git" => !read_only_git(&args["args"]) && (ask || risky_git(&args["args"])),
        name if name == platform.shell() => ask || risky_shell(platform, &args["command"], cwd),
        "skill" => false,
        _ => true,
    }
}
/// Native skill readers are the read-only portion of the source's `skill` tool.
pub fn native_name(name: &str) -> &str {
    if matches!(name, "read_skill" | "read_skill_file") {
        "skill"
    } else {
        name
    }
}
