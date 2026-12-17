//! Pure parsing for the effect/place labels on source approval cards.
use super::*;
use serde_json::json;

enum Pattern {
    Plain(Regex),
    Except {
        prefix: Regex,
        entire: Regex,
        excluded: Regex,
        suffix: Regex,
    },
}
impl Pattern {
    fn new(value: &Value) -> Self {
        let source = value["source"].as_str().expect("source expression");
        let flags = value["flags"].as_str().unwrap_or("");
        let Some(start) = source.find("(?!") else {
            return Self::Plain(source_regex(source, flags));
        };
        let mut depth = 1;
        let mut escape = false;
        let mut class = false;
        let mut end = None;
        for (at, c) in source[start + 3..].char_indices() {
            if escape {
                escape = false;
                continue;
            }
            if c == '\\' {
                escape = true;
                continue;
            }
            if c == '[' {
                class = true;
            } else if c == ']' {
                class = false;
            }
            if !class {
                if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(start + 3 + at);
                        break;
                    }
                }
            }
        }
        let end = end.expect("closed recorded negative lookahead");
        let prefix = &source[..start];
        Self::Except {
            prefix: source_regex(prefix, flags),
            entire: source_regex(&format!("^(?:{prefix})$"), flags),
            excluded: source_regex(&format!("^(?:{})", &source[start + 3..end]), flags),
            suffix: source_regex(&format!("^(?:{})", &source[end + 1..]), flags),
        }
    }
    fn test(&self, text: &str) -> bool {
        match self {
            Self::Plain(regex) => regex.is_match(text),
            Self::Except {
                prefix,
                entire,
                excluded,
                suffix,
            } => prefix.find_iter(text).any(|found| {
                // Consider all prefix endings so optional redirection characters
                // can backtrack exactly as the original JavaScript expression.
                text[found.start()..found.end()]
                    .char_indices()
                    .map(|(at, _)| found.start() + at)
                    .chain(std::iter::once(found.end()))
                    .any(|at| {
                        suffix.is_match(&text[at..])
                            && !excluded.is_match(&text[at..])
                            && entire.is_match(&text[found.start()..at])
                    })
            }),
        }
    }
}
struct Effect {
    name: String,
    words: Vec<String>,
    patterns: Vec<Pattern>,
}
struct Data {
    raw: Value,
    posix: Vec<Effect>,
    windows: Vec<Effect>,
    reads: Regex,
}
fn effects(raw: &Value, windows: bool) -> Vec<Effect> {
    raw.as_array()
        .expect("effects")
        .iter()
        .map(|row| Effect {
            name: row[0].as_str().unwrap().into(),
            words: row[1]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().into())
                .collect(),
            patterns: if windows {
                row.get(2)
                    .filter(|v| !v.is_null())
                    .map(|v| vec![Pattern::new(v)])
                    .unwrap_or_default()
            } else {
                row[2]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(Pattern::new)
                    .collect()
            },
        })
        .collect()
}
static DATA: LazyLock<Data> = LazyLock::new(|| {
    let raw: Value =
        serde_json::from_str(include_str!("approval-data.json")).expect("recorded approval data");
    Data {
        posix: effects(&raw["POSIX_EFFECTS"], false),
        windows: effects(&raw["SHELL_EFFECTS"], true),
        reads: source_regex(raw["READ_COMMAND"]["source"].as_str().unwrap(), ""),
        raw,
    }
});
fn has(key: &str, word: &str) -> bool {
    DATA.raw[key]
        .as_array()
        .is_some_and(|words| words.iter().any(|s| s == word))
}
fn values(key: &str, word: &str) -> Vec<&'static str> {
    DATA.raw[key][word]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}
fn rx(pattern: &str, text: &str) -> bool {
    source_regex(pattern, "").is_match(text)
}
fn quoted(text: &str, windows: bool) -> String {
    source_regex(
        if windows {
            r#"'[^']*'|"(?:[^"`]|`.)*""#
        } else {
            r#"'[^']*'|"(?:[^"\\]|\\.)*""#
        },
        "",
    )
    .replace_all(text, "\"\"")
    .into_owned()
}
pub(super) fn git_effect(args: &Value) -> &'static str {
    let args = git_args(args);
    let command = args.first().and_then(Value::as_str).unwrap_or("");
    let rest = &args[usize::from(!args.is_empty())..];
    let has = |s: &str| rest.iter().any(|v| v == s);
    if ["push", "pull", "fetch", "clone"].contains(&command) {
        "online"
    } else if ["clean", "restore", "rm"].contains(&command)
        || (command == "reset" && has("--hard"))
        || (command == "checkout" && (has("--") || has(".")))
        || (command == "branch" && ["-D", "-d", "--delete"].iter().any(|s| has(s)))
        || (command == "stash" && rest.first().is_some_and(|v| v == "drop" || v == "clear"))
    {
        "delete"
    } else if read_only_git(&json!(args)) {
        "read"
    } else if ["add", "commit", "init", "tag", "branch", "notes"].contains(&command) {
        "record"
    } else {
        "change"
    }
}
fn windows_segments(code: &str) -> Vec<String> {
    let chars = code.chars().collect::<Vec<_>>();
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut quote = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            part.push(c);
            if c == '`' && q == '"' {
                i += 1;
                if let Some(c) = chars.get(i) {
                    part.push(*c);
                }
            } else if c == q {
                quote = None;
            }
        } else if matches!(c, '\'' | '"') {
            quote = Some(c);
            part.push(c);
        } else if "|;\n{}()".contains(c) || (c == '&' && chars.get(i + 1) == Some(&'&')) {
            parts.push(std::mem::take(&mut part));
        } else {
            part.push(c);
        }
        i += 1;
    }
    parts.push(part);
    let assignments = source_regex(r"^(\$[\w:.]+\s*=\s*)+", "");
    let prefix = source_regex(r"^[&.]\s*", "");
    parts
        .into_iter()
        .map(|p| {
            let p = assignments.replace(p.trim_matches(whitespace), "");
            prefix.replace(&p, "").into_owned()
        })
        .filter(|p| !p.is_empty())
        .collect()
}
fn windows_tokens(part: &str) -> Vec<String> {
    source_regex(r#""((?:[^"`]|`.)*)"|'([^']*)'|(\S+)"#, "")
        .captures_iter(part)
        .map(|m| {
            m.get(1)
                .or_else(|| m.get(2))
                .or_else(|| m.get(3))
                .unwrap()
                .as_str()
                .into()
        })
        .collect()
}

struct Segments {
    parts: Vec<String>,
    text: String,
}
fn posix_segments(code: &str) -> Segments {
    let chars = code.chars().collect::<Vec<_>>();
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut quote = None;
    let mut outer: Vec<(String, Option<char>, char)> = Vec::new();
    let mut heredocs = Vec::<(String, bool)>::new();
    let mut dropped = Vec::new();
    let mut i = 0;
    let past = |from: usize, close: &str| {
        let target = close.chars().collect::<Vec<_>>();
        (from..chars.len())
            .find(|at| chars[*at..].starts_with(&target))
            .map_or(chars.len(), |at| at + target.len())
    };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied().unwrap_or('\0');
        if quote == Some('\'') {
            part.push(c);
            if c == '\'' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '\\' {
            part.push(c);
            if next != '\0' {
                part.push(next);
            }
            i += 2;
            continue;
        }
        if c == '$' && next == '(' && chars.get(i + 2) == Some(&'(') {
            let end = past(i + 3, "))");
            part.extend(chars[i..end].iter());
            i = end;
            continue;
        }
        if c == '$' && next == '(' {
            outer.push((std::mem::take(&mut part), quote, ')'));
            quote = None;
            i += 2;
            continue;
        }
        if c == '`' {
            if outer.last().is_some_and(|v| v.2 == '`') {
                let (p, q, _) = outer.pop().unwrap();
                parts.push(std::mem::replace(&mut part, format!("{p}\"\"")));
                quote = q;
            } else {
                outer.push((std::mem::take(&mut part), quote, '`'));
                quote = None;
            }
            i += 1;
            continue;
        }
        if quote == Some('"') {
            part.push(c);
            if c == '"' {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == ')' && outer.last().is_some_and(|v| v.2 == ')') {
            let (p, q, _) = outer.pop().unwrap();
            parts.push(std::mem::replace(&mut part, format!("{p}\"\"")));
            quote = q;
            i += 1;
            continue;
        }
        if matches!(c, '\'' | '"') {
            quote = Some(c);
            part.push(c);
            i += 1;
            continue;
        }
        if c == '$' && next == '{' {
            let end = past(i + 2, "}");
            part.extend(chars[i..end].iter());
            i = end;
            continue;
        }
        if c == '#' && (part.is_empty() || part.ends_with(whitespace)) {
            let stop = (i..chars.len())
                .find(|at| chars[*at] == '\n')
                .unwrap_or(chars.len());
            dropped.push((i, stop));
            i = stop;
            continue;
        }
        if c == '<' && next == '<' && chars.get(i + 2) != Some(&'<') {
            let shown = chars[i..chars.len().min(i + 200)]
                .iter()
                .collect::<String>();
            if let Some(m) = source_regex(
                r#"^<<(-?)[ \t]*(?:'([^'\n]*)'|"([^"\n]*)"|\\?([^\s;&|<>()]+))"#,
                "",
            )
            .captures(&shown)
            {
                let word = m
                    .get(2)
                    .or_else(|| m.get(3))
                    .or_else(|| m.get(4))
                    .unwrap()
                    .as_str()
                    .into();
                heredocs.push((word, &m[1] == "-"));
                let shown = m.get(0).unwrap().as_str();
                part.push_str(shown);
                i += shown.chars().count();
                continue;
            }
        }
        if c == '\n' {
            parts.push(std::mem::take(&mut part));
            let from = i + 1;
            for (word, tabs) in heredocs.drain(..) {
                loop {
                    let from = i.saturating_add(1).min(chars.len());
                    let end = (from..chars.len()).find(|at| chars[*at] == '\n');
                    let line = chars[from..end.unwrap_or(chars.len())]
                        .iter()
                        .collect::<String>();
                    i = end.unwrap_or(chars.len());
                    let line = if tabs {
                        line.trim_start_matches('\t')
                    } else {
                        &line
                    };
                    if end.is_none() || line.trim_end_matches(whitespace) == word {
                        break;
                    }
                }
            }
            if i >= from {
                dropped.push((from, i));
            }
            i += 1;
            continue;
        }
        if matches!(c, ';' | '(' | ')') {
            parts.push(std::mem::take(&mut part));
            i += 1;
            continue;
        }
        if c == '|' {
            if part.ends_with('>') {
                part.push(c);
            } else {
                parts.push(std::mem::take(&mut part));
                if matches!(next, '|' | '&') {
                    i += 1;
                }
            }
            i += 1;
            continue;
        }
        if c == '&' {
            if next == '&' {
                parts.push(std::mem::take(&mut part));
                i += 2;
                continue;
            } else if next == '>' || part.ends_with(['<', '>']) {
                part.push(c);
            } else {
                parts.push(std::mem::take(&mut part));
            }
            i += 1;
            continue;
        }
        if matches!(c, '{' | '}')
            && (part.is_empty() || part.ends_with(whitespace))
            && (next == '\0' || whitespace(next) || next == ';')
        {
            parts.push(std::mem::take(&mut part));
            i += 1;
            continue;
        }
        part.push(c);
        i += 1;
    }
    while let Some((p, q, _)) = outer.pop() {
        parts.push(std::mem::replace(&mut part, format!("{p}\"\"")));
        quote = q;
    }
    let _ = quote;
    parts.push(part);
    let mut visible = chars;
    for (from, to) in dropped.into_iter().rev() {
        visible.drain(from..to);
    }
    Segments {
        parts: parts
            .into_iter()
            .map(|p| p.trim_matches(whitespace).into())
            .filter(|p: &String| !p.is_empty())
            .collect(),
        text: visible.iter().collect(),
    }
}
fn posix_tokens(part: &str) -> Vec<String> {
    let chars = part.chars().collect::<Vec<_>>();
    let mut list = Vec::new();
    let mut token = String::new();
    let mut has = false;
    let mut quote = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if quote == Some('\'') {
            if c == '\'' {
                quote = None;
            } else {
                token.push(c);
            }
            i += 1;
            continue;
        }
        if quote == Some('"') {
            if c == '"' {
                quote = None;
            } else if c == '\\' && chars.get(i + 1).is_some_and(|c| "\"\\$`\n".contains(*c)) {
                i += 1;
                if chars[i] != '\n' {
                    token.push(chars[i]);
                }
            } else {
                token.push(c);
            }
            i += 1;
            continue;
        }
        if c == '\\' {
            i += 1;
            if i < chars.len() && chars[i] != '\n' {
                token.push(chars[i]);
                has = true;
            }
            i += 1;
            continue;
        }
        if matches!(c, '\'' | '"') {
            quote = Some(c);
            has = true;
            i += 1;
            continue;
        }
        if whitespace(c) {
            if has {
                list.push(std::mem::take(&mut token));
            }
            has = false;
            i += 1;
            continue;
        }
        if matches!(c, '<' | '>') {
            let mut op = if has && rx(r"^(\d+|&)$", &token) {
                has = false;
                std::mem::take(&mut token)
            } else {
                if has {
                    list.push(std::mem::take(&mut token));
                }
                has = false;
                String::new()
            };
            op.push(c);
            while chars.get(i + 1).is_some_and(|c| matches!(*c, '<' | '>')) && op.len() < 5 {
                i += 1;
                op.push(chars[i]);
            }
            if chars.get(i + 1).is_some_and(|c| "&|-".contains(*c)) {
                i += 1;
                op.push(chars[i]);
            }
            list.push(op);
            i += 1;
            continue;
        }
        token.push(c);
        has = true;
        i += 1;
    }
    if has {
        list.push(token);
    }
    list
}
fn redirect(s: &str) -> bool {
    rx(r"^(\d*|&)(>>?|<<?<?|<>)[&|-]?$", s)
}
fn posix_command(tokens: &[String]) -> (String, usize) {
    let mut k = 0;
    let mut name = String::new();
    loop {
        while k < tokens.len() && (redirect(&tokens[k]) || rx(r"^[A-Za-z_]\w*=", &tokens[k])) {
            k += if redirect(&tokens[k]) { 2 } else { 1 };
        }
        if k >= tokens.len() {
            return (if name.is_empty() { ":".into() } else { name }, k);
        }
        name = tokens[k].rsplit('/').next().unwrap_or("").into();
        if DATA.raw["POSIX_PREFIXES"].get(&name).is_none()
            || (name == "command" && tokens.get(k + 1).is_some_and(|s| s == "-v" || s == "-V"))
        {
            return (
                if name.starts_with('-') {
                    ":".into()
                } else {
                    name
                },
                k,
            );
        }
        let options = values("POSIX_PREFIXES", &name);
        k += 1;
        while k < tokens.len() && tokens[k].starts_with('-') && tokens[k].len() > 1 {
            k += if options.contains(&tokens[k].as_str()) {
                2
            } else {
                1
            };
        }
        if name == "timeout" && k < tokens.len() {
            k += 1;
        }
    }
}
pub(super) fn command_effect(platform: Platform, code: &str) -> String {
    if platform == Platform::Windows {
        let parts = windows_segments(code);
        let words = parts
            .iter()
            .map(|p| p.split(whitespace).next().unwrap_or("").to_lowercase())
            .collect::<Vec<_>>();
        let text = quoted(code, true);
        for effect in &DATA.windows {
            if words.iter().any(|w| effect.words.contains(w))
                || effect.patterns.iter().any(|p| p.test(&text))
            {
                return effect.name.clone();
            }
        }
        let reads = words.iter().all(|word| {
            if rx(r"^[$\d-]", word) {
                !rx(r"\.\w+$", word)
            } else {
                DATA.reads.is_match(word) || has("READ_WORDS", word)
            }
        });
        return if !parts.is_empty() && reads && !text.contains("::") {
            "read"
        } else {
            "run"
        }
        .into();
    }
    let parts = posix_segments(code);
    let mut words = Vec::new();
    let mut more = Vec::new();
    for part in &parts.parts {
        let tokens = posix_tokens(part);
        let (name, at) = posix_command(&tokens);
        let args = tokens.get(at + 1..).unwrap_or(&[]);
        if name == "git" {
            let mut k = 0;
            while k < args.len() && args[k].starts_with('-') {
                k += if args[k] == "-C" || args[k] == "-c" {
                    2
                } else {
                    1
                };
            }
            more.push(git_effect(&json!(args.get(k..).unwrap_or(&[]))).to_owned());
            continue;
        }
        if rx(r"^(ba|z|da|k)?sh$", &name)
            && let Some(at) = args.iter().position(|s| s == "-c")
        {
            more.push(command_effect(
                platform,
                args.get(at + 1).map_or("", String::as_str),
            ));
            continue;
        }
        if name == "find" {
            for (k, arg) in args.iter().enumerate() {
                if ["-exec", "-execdir", "-ok", "-okdir"].contains(&arg.as_str()) {
                    words.push(posix_command(&args[k + 1..]).0);
                }
            }
        }
        words.push(name);
    }
    let text = quoted(&parts.text, false);
    let own = DATA
        .posix
        .iter()
        .find(|effect| {
            words.iter().any(|w| effect.words.contains(w))
                || effect.patterns.iter().any(|p| p.test(&text))
        })
        .map(|e| e.name.as_str())
        .unwrap_or_else(|| {
            if !parts.parts.is_empty() && words.iter().all(|w| has("POSIX_READS", w)) {
                "read"
            } else {
                "run"
            }
        });
    let rank = [
        "delete", "system", "install", "change", "online", "record", "run", "read",
    ];
    more.into_iter().fold(own.to_owned(), |best, effect| {
        if rank.iter().position(|s| *s == effect) < rank.iter().position(|s| *s == best) {
            effect
        } else {
            best
        }
    })
}
fn home(platform: Platform, path: &str) -> Option<usize> {
    let shown = if platform == Platform::Windows {
        path.to_lowercase()
    } else {
        path.into()
    };
    let candidates = if platform == Platform::Windows {
        vec!["$home", "$env:userprofile", "~"]
    } else {
        vec!["$HOME", "${HOME}", "~"]
    };
    candidates
        .into_iter()
        .find(|prefix| {
            shown.strip_prefix(prefix).is_some_and(|rest| {
                rest.is_empty()
                    || rest.starts_with('/')
                    || (platform == Platform::Windows && rest.starts_with('\\'))
            })
        })
        .map(str::len)
}
fn parts_of(platform: Platform, path: &str) -> Vec<&str> {
    let path = &path[home(platform, path).unwrap_or(0)..];
    path.split(['\\', '/'])
        .filter(|s| !s.is_empty() && *s != ".")
        .collect()
}
pub(super) fn place(platform: Platform, path: &str, cwd: &str) -> Value {
    let raw = if platform == Platform::Windows {
        path.trim_end_matches(['\\', '/'])
    } else {
        let trimmed = path.trim_end_matches(['\\', '/']);
        if trimmed.is_empty() && !path.is_empty() {
            &path[..path.char_indices().nth(1).map_or(path.len(), |v| v.0)]
        } else {
            trimmed
        }
    };
    let parts = parts_of(platform, raw);
    let last = parts.last().copied();
    let label = if let Some(last) = last {
        if last.contains(['*', '?']) && parts.len() > 1 {
            parts[parts.len() - 2..].join(&platform.sep().to_string())
        } else {
            last.into()
        }
    } else if home(platform, raw).is_some() {
        "approve.home".into()
    } else if raw == "/" {
        "/".into()
    } else {
        cwd.split(['\\', '/'])
            .rfind(|s| !s.is_empty())
            .unwrap_or(raw)
            .into()
    };
    json!({"kind":if rx(r"\.[\w*]{1,8}$",last.unwrap_or("")){"file"}else{"folder"},"label":label,"title":raw})
}
fn distinct(platform: Platform, places: Vec<Value>) -> Vec<Value> {
    let mut list: Vec<Value> = Vec::new();
    for place in places {
        let key = place["title"].as_str().unwrap_or("");
        if let Some(at) = list.iter().position(|p| {
            if platform == Platform::Windows {
                p["title"].as_str().unwrap_or("").to_lowercase() == key.to_lowercase()
            } else {
                p["title"] == key
            }
        }) {
            list[at] = place;
        } else {
            list.push(place);
        }
    }
    let labels = list
        .iter()
        .map(|p| p["label"].as_str().unwrap_or("").to_owned())
        .collect::<Vec<_>>();
    for item in &mut list {
        if labels
            .iter()
            .filter(|label| label.as_str() == item["label"].as_str().unwrap_or(""))
            .count()
            > 1
        {
            let parts = parts_of(platform, item["title"].as_str().unwrap_or(""));
            if parts.len() > 1 {
                item["label"] = json!(parts[parts.len() - 2..].join(&platform.sep().to_string()));
            }
        }
    }
    list
}
fn windows_paths(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in windows_segments(code) {
        let tokens = windows_tokens(&part);
        let command = tokens.first().map_or("", String::as_str).to_lowercase();
        let mut positional = has("FILE_COMMANDS", &command);
        let mut i = 1;
        while i < tokens.len() {
            let arg = &tokens[i];
            if source_regex(
                r"^-(path|literalpath|destination|outfile|filepath|target|workingdirectory)$",
                "i",
            )
            .is_match(arg)
            {
                i += 1;
                if let Some(value) = tokens.get(i) {
                    found.push(value.clone());
                }
                i += 1;
                continue;
            }
            if let Some(m) = source_regex(r"^\d?>>?(.*)$", "").captures(arg) {
                if !m[1].is_empty() {
                    found.push(m[1].into());
                } else {
                    i += 1;
                    if let Some(value) = tokens.get(i) {
                        found.push(value.clone());
                    }
                }
                i += 1;
                continue;
            }
            if arg.starts_with('-') {
                positional=positional&&!source_regex(r"^-(filter|include|exclude|pattern|encoding|value|itemtype|name|newname|argumentlist)$","i").is_match(arg);
                i += 1;
                continue;
            }
            if positional || home(Platform::Windows, arg).is_some() || rx(r"^[a-zA-Z]:[\\/]", arg) {
                found.push(arg.clone());
            }
            positional = false;
            i += 1;
        }
    }
    found
}
fn option_value(args: &[String], at: &mut usize, eq: Option<usize>) -> Option<String> {
    if let Some(eq) = eq {
        Some(args[*at][eq + 1..].into())
    } else {
        *at += 1;
        args.get(*at).cloned()
    }
}
fn posix_paths(code: &str) -> Vec<String> {
    let mut found = Vec::new();
    for part in posix_segments(code).parts {
        let tokens = posix_tokens(&part);
        let (name, at) = posix_command(&tokens);
        let command = tokens.get(at).map_or("", String::as_str);
        if command.starts_with("./")
            || command.starts_with("../")
            || home(Platform::Linux, command).is_some()
        {
            found.push(command.into());
        }
        let paths = values("POSIX_PATH_OPTIONS", &name);
        let values = values("POSIX_VALUES", &name);
        let stops = values_from("POSIX_STOPS", &name);
        let mut collect = has("POSIX_FILES", &name);
        let mut leading = DATA.raw["POSIX_LEADING"][&name].as_u64().unwrap_or(0);
        let mut options = true;
        let mut k = at + 1;
        while k < tokens.len() {
            let arg = &tokens[k];
            if redirect(arg) {
                if rx(r"^[^<]*>[>|]?$", arg)
                    && let Some(value) = tokens.get(k + 1)
                {
                    found.push(value.clone());
                }
                k += 2;
                continue;
            }
            if options && arg.starts_with('-') && arg.len() > 1 {
                if arg == "--" {
                    options = false;
                    k += 1;
                    continue;
                }
                let eq = arg.find('=').filter(|at| *at > 0);
                let flag = eq.map_or(arg.as_str(), |at| &arg[..at]);
                if stops.contains(&flag) {
                    let inner = option_value(&tokens, &mut k, eq);
                    if flag == "-c" && rx(r"^(ba|z|da|k)?sh$", &name) {
                        found.extend(posix_paths(inner.as_deref().unwrap_or("")));
                    }
                    collect = false;
                } else if paths.contains(&flag) {
                    if let Some(value) = option_value(&tokens, &mut k, eq) {
                        found.push(value);
                    }
                } else if values.contains(&flag) {
                    option_value(&tokens, &mut k, eq);
                    if rx(r"^-(e|f)$|^--(regexp|file|expression)$", flag) {
                        leading = 0;
                    }
                } else if name == "sed"
                    && arg == "-i"
                    && tokens.get(k + 1).is_some_and(|s| rx(r"^(\.\w*)?$", s))
                {
                    k += 1;
                } else if name == "xattr" && rx(r"^-[a-z]*[dpw]", arg) {
                    leading = if arg.contains('w') { 2 } else { 1 };
                } else if name == "find" {
                    collect = false;
                }
                k += 1;
                continue;
            }
            if collect && leading > 0 {
                leading -= 1;
                k += 1;
                continue;
            }
            if collect {
                found.push(arg.clone());
                if has("POSIX_FIRST", &name) {
                    collect = false;
                }
                k += 1;
                continue;
            }
            if home(Platform::Linux, arg).is_some() || (arg.starts_with('/') && arg.len() > 1) {
                found.push(arg.clone());
            }
            k += 1;
        }
    }
    found
}
fn values_from(key: &str, name: &str) -> Vec<&'static str> {
    values(key, name)
}
pub(super) fn command_places(platform: Platform, code: &str, cwd: &str) -> Vec<Value> {
    let paths = if platform == Platform::Windows {
        windows_paths(code)
    } else {
        posix_paths(code)
    };
    let paths = paths
        .into_iter()
        .filter(|path| {
            if platform == Platform::Windows {
                !path.is_empty()
                    && !(path.starts_with('$')
                        && !source_regex(r"^\$(HOME\b|env:USERPROFILE\b)", "i").is_match(path))
                    && !source_regex(r"^(HK\w+|Registry)::?", "i").is_match(path)
            } else {
                !path.is_empty()
                    && path != "{}"
                    && path != "-"
                    && !rx(r"^\d+$|^/dev/|://|^[\w.@-]+:", path)
                    && !(path.starts_with('$') && !rx(r"^\$(HOME\b|\{HOME\})", path))
            }
        })
        .map(|path| place(platform, &path, cwd))
        .collect();
    distinct(platform, paths)
}
