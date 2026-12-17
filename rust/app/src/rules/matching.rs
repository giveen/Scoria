use crate::js_value::{self, string, truthy};
use anyhow::{Result, bail};
use regress::{BudgetedMatch, Flags, Regex};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_PATTERN: usize = 8192;
const MAX_TEXT: usize = 1024 * 1024;
const BACKTRACKS: u64 = 100_000;
const EVENTS: [(&str, Option<&str>); 17] = [
    ("SessionStart", Some("source")),
    ("UserPromptSubmit", None),
    ("PreToolUse", Some("tool")),
    ("PermissionRequest", Some("tool")),
    ("PostToolUse", Some("tool")),
    ("PostToolUseFailure", Some("tool")),
    ("PostToolBatch", None),
    ("Notification", Some("notification_type")),
    ("SubagentStart", Some("agent_type")),
    ("SubagentStop", Some("agent_type")),
    ("TaskCreated", None),
    ("TaskCompleted", None),
    ("Stop", None),
    ("StopFailure", Some("error")),
    ("PreCompact", Some("trigger")),
    ("PostCompact", Some("trigger")),
    ("PostModelSwitch", Some("to_model")),
];

pub struct Matcher<'a> {
    cancel: &'a AtomicBool,
    deadline: Instant,
    patterns: BTreeMap<(String, bool), Option<Regex>>,
}
impl<'a> Matcher<'a> {
    pub fn new(cancel: &'a AtomicBool) -> Self {
        Self::with_deadline(cancel, Instant::now() + Duration::from_secs(5))
    }
    pub fn with_deadline(cancel: &'a AtomicBool, deadline: Instant) -> Self {
        Self {
            cancel,
            deadline,
            patterns: BTreeMap::new(),
        }
    }
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            bail!("Rule matching cancelled")
        }
        if Instant::now() >= self.deadline {
            bail!("Rule matching timed out")
        }
        Ok(())
    }
    fn compile(&mut self, pattern: &str, icase: bool) -> Result<Option<&Regex>> {
        self.check()?;
        if pattern.len() > MAX_PATTERN * 4 || pattern.encode_utf16().count() > MAX_PATTERN {
            bail!("Rule pattern exceeds {MAX_PATTERN} UTF-16 units")
        }
        let key = (pattern.to_owned(), icase);
        if !self.patterns.contains_key(&key) {
            if self.patterns.len() >= 128 {
                self.patterns.pop_first();
            }
            let regex = Regex::from_unicode(
                pattern.encode_utf16().map(u32::from),
                Flags {
                    icase,
                    ..Default::default()
                },
            )
            .ok();
            self.patterns.insert(key.clone(), regex);
        }
        self.check()?;
        Ok(self.patterns.get(&key).and_then(Option::as_ref))
    }
    pub fn valid_regex(&mut self, pattern: &str) -> Result<bool> {
        Ok(self.compile(pattern, false)?.is_some())
    }
    pub fn regex(&mut self, pattern: &str, icase: bool, text: &str) -> Result<bool> {
        if text.len() > MAX_TEXT * 4 || text.encode_utf16().count() > MAX_TEXT {
            bail!("Rule input exceeds {MAX_TEXT} UTF-16 units")
        }
        let Some(regex) = self.compile(pattern, icase)? else {
            return Ok(false);
        };
        let units: Vec<_> = text.encode_utf16().collect();
        let result = regex.find_from_ucs2_budgeted(&units, 0, BACKTRACKS);
        self.check()?;
        match result {
            BudgetedMatch::Match(_) => Ok(true),
            BudgetedMatch::NoMatch => Ok(false),
            BudgetedMatch::BudgetExhausted => {
                bail!("Rule regular expression exceeded its backtracking budget")
            }
        }
    }
    pub fn matches(&mut self, matcher: &Value, values: &[Value]) -> Result<bool> {
        self.check()?;
        let raw = if matcher.is_null() {
            String::new()
        } else {
            string(matcher)
        };
        let raw = js_value::trim(&raw);
        if raw.is_empty() || raw == "*" {
            return Ok(true);
        }
        let values: Vec<_> = values.iter().filter(|v| !v.is_null()).map(string).collect();
        if raw
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_- ,|".contains(&c))
        {
            let names: Vec<_> = raw
                .split(['|', ','])
                .map(js_value::trim)
                .filter(|v| !v.is_empty())
                .collect();
            return Ok(values.iter().any(|v| names.contains(&v.as_str())));
        }
        for value in values {
            if self.regex(raw, false, &value)? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    fn glob(&mut self, pattern: &str, text: &str, whole: bool) -> Result<bool> {
        self.regex(&glob_pattern(pattern, whole), true, text)
    }
    pub fn permitted(&mut self, rule: &Value, facts: &Value) -> Result<bool> {
        self.check()?;
        let raw = string_or_empty(rule);
        let raw = js_value::trim(&raw);
        let (tool, pattern) = if let Some((tool, rest)) = raw.split_once('(') {
            let Some(pattern) = rest.strip_suffix(')') else {
                return Ok(false);
            };
            if pattern
                .chars()
                .any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
            {
                return Ok(false);
            }
            (tool, Some(pattern))
        } else {
            (raw, None)
        };
        let mut chars = tool.bytes();
        if !chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == b'_')
            || !chars.all(|c| c.is_ascii_alphanumeric() || c == b'_')
        {
            return Ok(false);
        }
        if facts["tool_name"] != tool && facts["tool"] != tool {
            return Ok(false);
        }
        let Some(pattern) = pattern.filter(|p| !p.is_empty() && *p != "*") else {
            return Ok(true);
        };
        if facts.get("command").is_some()
            && matches!(facts["tool_name"].as_str(), Some("Bash" | "PowerShell"))
        {
            for part in command_parts(&facts["command"]) {
                if self.glob(pattern, &part, true)? {
                    return Ok(true);
                }
            }
            return self.glob(pattern, &string(&facts["command"]), true);
        }
        if truthy(&facts["path"]) {
            let full = slashes(&string(&facts["path"]));
            let pattern = slashes(pattern);
            let relative = pattern.strip_prefix("./").unwrap_or(&pattern);
            return Ok(self.glob(&pattern, &full, true)?
                || self.glob(&format!("**/{relative}"), &full, true)?
                || self.glob(&pattern, full.rsplit('/').next().unwrap_or_default(), true)?);
        }
        if truthy(&facts["url"]) {
            if let Some(domain) = pattern.strip_prefix("domain:") {
                return self.glob(domain, &string_or_empty(&facts["site"]), true);
            }
            return self.glob(pattern, &string(&facts["url"]), true);
        }
        let input = if truthy(&facts["tool_input"]) {
            facts["tool_input"].clone()
        } else {
            serde_json::json!({})
        };
        self.glob(pattern, &js_value::json_stringify(&input), true)
    }
    fn op(&mut self, op: &str, a: &str, b: &str) -> Result<bool> {
        self.check()?;
        Ok(match op {
            "inFolder" => {
                let path = folder(a);
                let want = folder(b);
                !want.is_empty() && (path == want || path.starts_with(&(want + "/")))
            }
            "is" => a.to_lowercase() == b.to_lowercase(),
            "isNot" => a.to_lowercase() != b.to_lowercase(),
            "contains" => a.to_lowercase().contains(&b.to_lowercase()),
            "notContains" => !a.to_lowercase().contains(&b.to_lowercase()),
            "startsWith" => a.to_lowercase().starts_with(&b.to_lowercase()),
            "endsWith" => a.to_lowercase().ends_with(&b.to_lowercase()),
            "matches" => self.glob(b, a, true)? || self.glob(b, a, false)?,
            "regex" => self.regex(b, true, a)?,
            "isOn" => a == "true",
            _ => false,
        })
    }
    pub fn holds(&mut self, condition: &Value, facts: &Value) -> Result<bool> {
        let Some(op) = condition["op"].as_str().filter(|op| {
            [
                "inFolder",
                "is",
                "isNot",
                "contains",
                "notContains",
                "startsWith",
                "endsWith",
                "matches",
                "regex",
                "isOn",
            ]
            .contains(op)
        }) else {
            return Ok(false);
        };
        let field = condition.get("field").map_or("undefined".into(), string);
        let value = facts
            .get(&field)
            .filter(|v| !v.is_null())
            .map_or(String::new(), string);
        let want = condition
            .get("value")
            .filter(|v| !v.is_null())
            .map_or(String::new(), string);
        if field == "command" && matches!(op, "startsWith" | "is") {
            if self.op(op, &value, &want)? {
                return Ok(true);
            }
            for part in command_parts(&serde_json::json!(value)) {
                if self.op(op, &part, &want)? {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        if field == "path" {
            let paths = facts["paths"]
                .as_array()
                .filter(|p| !p.is_empty())
                .map(|p| p.iter().map(string).collect::<Vec<_>>())
                .unwrap_or_else(|| vec![value]);
            if op == "inFolder" && truthy(&facts["command"]) {
                let mut any = false;
                for path in &paths {
                    any |= self.op(op, path, &want)?;
                }
                if !any {
                    let name = folder(&want);
                    let name = name.rsplit('/').next().unwrap_or_default();
                    if name.encode_utf16().count() > 1 {
                        let pattern =
                            format!(r#"(^|[\\/'"`\s(]){}([\\/'"`\s;|)]|$)"#, escape_regex(name));
                        if self.regex(&pattern, true, &string_or_empty(&facts["command"]))? {
                            return Ok(true);
                        }
                    }
                }
            }
            if matches!(op, "isNot" | "notContains") {
                for path in paths {
                    if !self.op(op, &path, &want)?
                        || !self.op(op, &slashes(&path), &slashes(&want))?
                    {
                        return Ok(false);
                    }
                }
                return Ok(true);
            }
            for path in paths {
                let path_slash = slashes(&path);
                let want_slash = slashes(&want);
                if self.op(op, &path, &want)?
                    || self.op(op, &path_slash, &want_slash)?
                    || op != "inFolder"
                        && self.op(
                            op,
                            path_slash.rsplit('/').next().unwrap_or_default(),
                            &want_slash,
                        )?
                {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        self.op(op, &value, &want)
    }
    pub fn applies(&mut self, rule: &Value, event: &str, facts: &Value) -> Result<bool> {
        self.check()?;
        if !truthy(rule) || rule["on"] == false || rule["event"] != event {
            return Ok(false);
        }
        let Some((_, matcher)) = EVENTS.iter().find(|(name, _)| *name == event) else {
            return Ok(false);
        };
        if let Some(field) = matcher.filter(|_| truthy(&rule["matcher"])) {
            let values = if field == "tool" {
                vec![facts["tool_name"].clone(), facts["tool"].clone()]
            } else {
                vec![facts[field].clone()]
            };
            if !self.matches(&rule["matcher"], &values)? {
                return Ok(false);
            }
        }
        if truthy(&rule["ccIf"]) && !self.permitted(&rule["ccIf"], facts)? {
            return Ok(false);
        }
        if truthy(&rule["if"]) {
            let Some(conditions) = rule["if"].as_array() else {
                bail!("Rule conditions must be an array")
            };
            if conditions.len() > 64 {
                bail!("Rule has more than 64 conditions")
            }
            for condition in conditions {
                if !self.holds(condition, facts)? {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn string_or_empty(v: &Value) -> String {
    if truthy(v) { string(v) } else { String::new() }
}
fn slashes(s: &str) -> String {
    s.replace('\\', "/")
}
fn folder(s: &str) -> String {
    slashes(s).trim_end_matches('/').to_lowercase()
}
fn escape_regex(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if r".*+?^${}()|[]\".contains(c) {
            out.push('\\')
        }
        out.push(c)
    }
    out
}
fn glob_pattern(pattern: &str, whole: bool) -> String {
    let mut escaped = String::new();
    for c in pattern.chars() {
        if r".+^${}()|[]\".contains(c) {
            escaped.push('\\')
        }
        escaped.push(c)
    }
    let body = escaped
        .replace("**", "\0")
        .replace(['*', '\0'], "[^]*")
        .replace('?', ".");
    if whole { format!("^{body}$") } else { body }
}
fn js_space(c: char) -> bool {
    c.is_whitespace() && c != '\u{85}' || c == '\u{feff}'
}
pub fn command_parts(command: &Value) -> Vec<String> {
    let raw = string_or_empty(command);
    static SPLIT: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"&&|\|\||;|\||\n").unwrap());
    SPLIT
        .split(&raw)
        .map(js_value::trim)
        .map(|part| {
            let mut rest = part;
            loop {
                let bytes = rest.as_bytes();
                let mut at = 0;
                if !bytes
                    .first()
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                {
                    break;
                }
                while bytes
                    .get(at)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    at += 1
                }
                if bytes.get(at) != Some(&b'=') {
                    break;
                }
                at += 1;
                let Some((space, _)) = rest[at..].char_indices().find(|(_, c)| js_space(*c)) else {
                    break;
                };
                at += space;
                while let Some(c) = rest[at..].chars().next().filter(|c| js_space(*c)) {
                    at += c.len_utf8()
                }
                rest = &rest[at..];
            }
            rest.to_owned()
        })
        .filter(|p| !p.is_empty())
        .collect()
}
