//! Pure proof journal. IO adapters and gate implementation live outside tool execution.
use crate::js_value::{string, truthy};
use serde_json::{Value, json};
use std::sync::LazyLock;
static ASSET: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/plan-proof.json"))
        .expect("proof source constants")
});
fn strval(value: Option<&Value>) -> String {
    value.map(string).unwrap_or("undefined".into())
}
fn orstr(value: &Value) -> String {
    if truthy(value) {
        string(value)
    } else {
        String::new()
    }
}
pub fn exit_code(text: &str) -> Value {
    static CODE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^Exit code (-?[0-9]+)").unwrap());
    CODE.captures(text)
        .and_then(|c| c[1].parse::<f64>().ok())
        .map(crate::js_value::number)
        .unwrap_or(Value::Null)
}
fn pattern(kind: &str, text: &str) -> bool {
    static PATTERNS: LazyLock<std::collections::BTreeMap<String, regress::Regex>> =
        LazyLock::new(|| {
            ASSET["patterns"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(kind, value)| {
                    (
                        kind.clone(),
                        regress::Regex::from_unicode(
                            value.as_str().unwrap().encode_utf16().map(u32::from),
                            regress::Flags::from("i"),
                        )
                        .expect("Source proof expression"),
                    )
                })
                .collect()
        });
    PATTERNS[kind]
        .find_from_ucs2(&text.encode_utf16().collect::<Vec<_>>(), 0)
        .next()
        .is_some()
}
fn base(text: &str) -> String {
    text.split(['\\', '/'])
        .rfind(|part| !part.is_empty())
        .unwrap_or(text)
        .into()
}
fn decode_uri(text: &str) -> anyhow::Result<String> {
    let mut out = vec![];
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        out.push(if byte == b'%' {
            let digit = |byte: u8| {
                char::from(byte)
                    .to_digit(16)
                    .ok_or_else(|| anyhow::anyhow!("Malformed file URI"))
            };
            let a = bytes
                .next()
                .ok_or_else(|| anyhow::anyhow!("Malformed file URI"))?;
            let b = bytes
                .next()
                .ok_or_else(|| anyhow::anyhow!("Malformed file URI"))?;
            (digit(a)? * 16 + digit(b)?) as u8
        } else {
            byte
        });
    }
    Ok(String::from_utf8(out)?)
}
fn array(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn msg(key: &str, values: &[(&str, String)]) -> String {
    static TOKEN: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\{([a-z]+)\}").unwrap());
    TOKEN
        .replace_all(
            ASSET["text"][key].as_str().unwrap(),
            |capture: &regex::Captures<'_>| {
                values
                    .iter()
                    .find(|(key, _)| *key == &capture[1])
                    .map(|(_, value)| value.clone())
                    .unwrap_or_else(|| capture[0].into())
            },
        )
        .into_owned()
}
pub fn read(
    name: &str,
    raw_args: &Value,
    output: &Value,
    place: impl Fn(&str) -> Value,
    worked: bool,
    shell: &str,
    checks: bool,
) -> Value {
    let args = if let Some(text) = raw_args.as_str() {
        serde_json::from_str(text).unwrap_or(Value::Null)
    } else {
        raw_args.clone()
    };
    let text = output.as_str().unwrap_or_default();
    let file = |value: &Value| {
        if truthy(value) {
            let shown = string(value);
            Some((place(&shown), shown))
        } else {
            None
        }
    };
    if matches!(name, "write_file" | "edit_file") {
        if !worked {
            return Value::Null;
        }
        if let Some((path, shown)) = file(&args["path"]) {
            let written = args
                .get(if name == "write_file" {
                    "content"
                } else {
                    "new_string"
                })
                .filter(|v| !v.is_null())
                .map(string)
                .unwrap_or_default();
            return json!({"kind":"change","path":path,"shown":shown,"how":if name=="write_file"&&super::js_regex(r"^Created\b",false,false).is_match(text){"added"}else{"changed"},"lines":if written.is_empty(){0}else{written.split('\n').count()},"by":"tool","text":super::prefix(&written,20000)});
        }
        return Value::Null;
    }
    if matches!(
        name,
        "read_file" | "pdf_pages" | "video_frames" | "list_files"
    ) {
        let path = args
            .get("path")
            .filter(|v| truthy(v))
            .cloned()
            .unwrap_or(json!(if name == "list_files" { "." } else { "" }));
        if worked && let Some((path, shown)) = file(&path) {
            return json!({"kind":"look","path":path,"shown":shown,"folder":name=="list_files","text":if name=="read_file"{super::prefix(text,20000)}else{String::new()}});
        }
        return Value::Null;
    }
    if name == shell || name == "git" {
        let command = if name == "git" {
            let values = if args["args"].is_array() {
                array(&args["args"]).to_vec()
            } else if truthy(&args["args"]) {
                vec![args["args"].clone()]
            } else {
                vec![]
            };
            format!(
                "git {}",
                values
                    .iter()
                    .map(|v| if v.is_null() {
                        String::new()
                    } else {
                        string(v)
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        } else {
            orstr(&args["command"])
        };
        let ended = json!({"command":super::prefix(&super::clean(&json!(command)),120),"code":exit_code(text)});
        let mut ran = ended.clone();
        ran["kind"] = json!("ran");
        let mut events = vec![ran];
        if name == shell && checks && super::is_check(&command) {
            let mut check = ended;
            check["kind"] = json!("check");
            events.push(check)
        }
        return json!(events);
    }
    if name == "fetch_url" {
        return if worked {
            json!({"kind":"opened","url":orstr(&args["url"]),"text":super::prefix(text,60000)})
        } else {
            Value::Null
        };
    }
    if matches!(name, "web_search" | "find_media") {
        return if worked {
            json!({"kind":"searched","media":name=="find_media","text":super::prefix(text,60000)})
        } else {
            Value::Null
        };
    }
    if let Some(action) = name.strip_prefix("browser_") {
        let url = text
            .split(['\r', '\n', '\u{2028}', '\u{2029}'])
            .find_map(|line| {
                super::js_regex(r"^URL: (\S+)", false, false)
                    .captures(line)
                    .map(|c| c[1].to_owned())
            })
            .or_else(|| {
                if name == "browser_read" {
                    super::js_regex(r"^(\S+://\S+)", false, false)
                        .captures(text)
                        .map(|c| c[1].to_owned())
                } else {
                    None
                }
            })
            .unwrap_or_default();
        let title = text
            .split(['\r', '\n', '\u{2028}', '\u{2029}'])
            .find_map(|line| line.strip_prefix("Page: "))
            .map(|title| super::clean(&json!(title)))
            .unwrap_or_default();
        return json!({"kind":"page","action":action,"ok":worked,"url":url,"title":title,"said":if worked{String::new()}else{super::prefix(&super::clean(&json!(text)),160)},"text":if worked{super::prefix(text,60000)}else{String::new()}});
    }
    if name == "show_pictures" {
        return json!(
            array(&args["pictures"])
                .iter()
                .filter_map(|item| file(&item["path"])
                    .map(|(path, shown)| json!({"kind":"look","path":path,"shown":shown})))
                .collect::<Vec<_>>()
        );
    }
    Value::Null
}
pub fn changes(found: &Value, place: impl Fn(&str) -> Value) -> Vec<Value> {
    let added = array(&found["added"]);
    ["touched","removed"].into_iter().flat_map(|key|array(&found[key]).iter().map(move|shown|(key,shown))).filter_map(|(key,shown)|{let path=place(&string(shown));truthy(&path).then(||json!({"kind":"change","path":path,"shown":shown,"how":if key=="removed"{"removed"}else if added.contains(shown){"added"}else{"changed"},"lines":0,"by":"command"}))}).collect()
}
#[derive(Clone, Default)]
pub struct Journal {
    pub log: Vec<Value>,
    pub seq: u64,
    pub step: u64,
    pub shown: Value,
    pub seen: Value,
}
impl Journal {
    pub fn begin(&mut self) {
        self.log.clear();
        self.seq = 0;
        self.step = 0;
        self.shown = json!({});
        self.seen = json!({});
    }
    pub fn closed(&mut self) {
        self.step = self.seq;
        self.shown = json!({});
    }
    pub fn note(&mut self, events: &[Value]) {
        for event in events {
            if !crate::js_value::truthy(event) {
                continue;
            }
            let mut event = match event {
                Value::Object(_) => event.clone(),
                Value::Array(values) => Value::Object(
                    values
                        .iter()
                        .enumerate()
                        .map(|(i, value)| (i.to_string(), value.clone()))
                        .collect(),
                ),
                Value::String(text) => Value::Object(
                    text.chars()
                        .enumerate()
                        .map(|(i, value)| (i.to_string(), json!(value.to_string())))
                        .collect(),
                ),
                _ => json!({}),
            };
            self.seq = self.seq.saturating_add(1);
            event["seq"] = json!(self.seq);
            self.log.push(event);
        }
        if self.log.len() > 600 {
            self.log.drain(..self.log.len() - 600);
        }
    }
}
/// Last event for each path, retaining the path's first insertion position.
pub fn moves(events: &[Value]) -> Value {
    let mut ends = Vec::<Value>::new();
    for event in events {
        if let Some(index) = ends
            .iter()
            .position(|old| old.get("path") == event.get("path"))
        {
            ends[index] = event.clone();
        } else {
            ends.push(event.clone());
        }
    }
    let base = |value: &Value| {
        crate::js_value::string(value)
            .split(['\\', '/'])
            .rfind(|part| !part.is_empty())
            .unwrap_or_default()
            .to_lowercase()
    };
    let mut from = vec![];
    let mut to = vec![];
    for gone in ends.iter().filter(|event| event["how"] == "removed") {
        if let Some(came) = ends.iter().find(|event| {
            event["how"] == "added"
                && !to.contains(&event["path"])
                && base(&event["shown"]) == base(&gone["shown"])
        }) {
            from.push(gone["path"].clone());
            to.push(came["path"].clone());
        }
    }
    json!({"from":from,"to":to})
}
pub fn short(saw: &[Value]) -> Vec<Value> {
    const ORDER: [&str; 9] = [
        "check", "judged", "site", "read", "shown", "page", "opened", "files", "ran",
    ];
    let mut saw = saw.to_vec();
    saw.sort_by_key(|item| {
        ORDER
            .iter()
            .position(|kind| item["k"] == *kind)
            .map(|index| index as isize)
            .unwrap_or(-1)
    });
    let mut kept = vec![];
    for item in saw {
        if !kept.iter().any(|old: &Value| old.get("k") == item.get("k")) {
            kept.push(item);
        }
        if kept.len() == 2 {
            break;
        }
    }
    kept
}
pub fn verdict(answer: &Value) -> Option<Value> {
    let text = if crate::js_value::truthy(answer) {
        crate::js_value::string(answer)
    } else {
        String::new()
    };
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if start > end {
        return None;
    }
    let found: Value = serde_json::from_str(&text[start..=end]).ok()?;
    Some(
        json!({"unmet":found["unmet"].as_array()?.iter().map(super::clean).filter(|item|!item.is_empty()).map(|item|super::prefix(&item,200)).take(6).collect::<Vec<_>>()}),
    )
}
/// Source encodeURIComponent on UTF-8 path segments, preserving an initial drive.
pub fn file_url(file: &Value) -> String {
    let path = crate::js_value::string(file).replace('\\', "/");
    let parts = path
        .split('/')
        .enumerate()
        .map(|(index, part)| {
            if index == 0
                && part.len() == 2
                && part.as_bytes()[0].is_ascii_alphabetic()
                && part.ends_with(':')
            {
                return part.into();
            }
            let mut encoded = String::new();
            for byte in part.bytes() {
                if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
                    encoded.push(byte as char)
                } else {
                    encoded.push_str(&format!("%{byte:02X}"));
                }
            }
            encoded
        })
        .collect::<Vec<_>>()
        .join("/");
    format!(
        "file://{}{parts}",
        if path.starts_with('/') { "" } else { "/" }
    )
}
pub fn describe(facts: &Value) -> String {
    use crate::js_value::{string, truthy};
    let field = |key: &str| facts.get(key).map(string).unwrap_or("undefined".into());
    let mut parts = vec![];
    if truthy(&facts["kind"]) {
        parts.push(field("kind"));
    }
    for (key, unit) in [("pages", "page"), ("slides", "slide")] {
        if truthy(&facts[key]) {
            parts.push(format!(
                "{} {unit}{}",
                field(key),
                if facts[key].as_f64() == Some(1.) {
                    ""
                } else {
                    "s"
                }
            ));
        }
    }
    if let Some(sheets) = facts["sheets"]
        .as_array()
        .filter(|values| !values.is_empty())
    {
        parts.push(format!(
            "sheets {}",
            sheets
                .iter()
                .map(|sheet| format!(
                    "{} ({} rows)",
                    sheet.get("name").map(string).unwrap_or("undefined".into()),
                    sheet.get("rows").map(string).unwrap_or("undefined".into())
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if truthy(&facts["rows"]) {
        parts.push(format!("{} rows", field("rows")));
    }
    if facts["words"].as_f64().is_some_and(f64::is_finite) {
        parts.push(format!("{} words", field("words")));
    }
    if let Some(headings) = facts["headings"]
        .as_array()
        .filter(|values| !values.is_empty())
    {
        parts.push(format!(
            "headings: {}",
            headings
                .iter()
                .map(|value| if value.is_null() {
                    String::new()
                } else {
                    string(value)
                })
                .collect::<Vec<_>>()
                .join(" / ")
        ));
    }
    if truthy(&facts["binary"]) || truthy(&facts["unreadable"]) {
        parts.push("its words could not be read by the app".into());
    }
    let start = super::clean(
        facts
            .get("excerpt")
            .filter(|value| truthy(value))
            .unwrap_or(&Value::Null),
    );
    let start = if start.encode_utf16().count() > 600 {
        format!("{}…", super::prefix(&start, 597))
    } else {
        start
    };
    format!(
        "{}{}",
        parts.join(", "),
        if start.is_empty() {
            String::new()
        } else {
            format!(". It begins: “{start}”")
        }
    )
}
pub fn judge_messages(request: &Value, docs: &[Value]) -> Vec<Value> {
    static ASSET: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../assets/plan-proof.json"))
            .expect("recorded proof judge")
    });
    let shown = docs
        .iter()
        .map(|doc| {
            let mut facts = doc["facts"].clone();
            facts["excerpt"] = json!("");
            format!(
                "### {}\n({})\n{}",
                doc.get("shown")
                    .map(crate::js_value::string)
                    .unwrap_or("undefined".into()),
                describe(&facts),
                doc["facts"]
                    .get("text")
                    .map(crate::js_value::string)
                    .unwrap_or("undefined".into())
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    vec![
        json!({"role":"system","content":ASSET["judge"]["system"]}),
        json!({"role":"user","content":format!("The user's request:\n\"\"\"\n{}\n\"\"\"\n\nThe files as they are now:\n\n{shown}",super::prefix(&crate::js_value::string(request),6000))}),
    ]
}
fn canon(text: &str) -> String {
    if let Ok(url) = reqwest::Url::parse(text) {
        let mut host = url.host_str().unwrap_or_default().to_lowercase();
        if let Some(port) = url.port() {
            host.push_str(&format!(":{port}"));
        }
        format!(
            "{}{}{}",
            host.strip_prefix("www.").unwrap_or(&host),
            url.path().trim_end_matches('/'),
            url.query().map(|q| format!("?{q}")).unwrap_or_default()
        )
    } else {
        text.to_lowercase()
    }
}
fn normal(text: &str) -> String {
    super::clean(&json!(text.to_lowercase().replace(
        ['“', '”', '«', '»', '„', '"', '\'', '’', '`', '*', '_'],
        ""
    )))
}
fn unique(values: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out = vec![];
    for value in values {
        if !out.contains(&value) {
            out.push(value)
        }
    }
    out
}
pub fn sources(all: &[Value], texts: &[String], given: &[String], writ: bool) -> Value {
    let opened = all
        .iter()
        .filter(|event| {
            event["kind"] == "opened" || (event["kind"] == "page" && truthy(&event["ok"]))
        })
        .map(|event| canon(&orstr(&event["url"])))
        .collect::<Vec<_>>();
    if opened.is_empty() && !all.iter().any(|event| event["kind"] == "searched") {
        return json!({"links":[],"quotes":[]});
    }
    let mut said = texts.join("\n");
    for pattern in [r"```[\s\S]*?```", r"`[^`\n]*`", r"!\[[^\]]*\]\([^)]*\)"] {
        said = super::js_regex(pattern, false, false)
            .replace_all(&said, " ")
            .into_owned();
    }
    let link = super::js_regex(r#"https?://[^\s)\]>"'«»“”]+"#, false, false);
    let shown = all
        .iter()
        .filter(|event| truthy(&event["media"]))
        .flat_map(|event| {
            link.find_iter(event["text"].as_str().unwrap_or_default())
                .map(|m| canon(m.as_str()))
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let links = unique(link.find_iter(&said).map(|m| {
        m.as_str()
            .trim_end_matches(['.', ',', ';', ':', '!', '?'])
            .to_owned()
    }))
    .into_iter()
    .filter(|url| {
        !super::js_regex(
            r"^(https?://(localhost|127\.0\.0\.1|\[::1\])|file:|ogpic:|data:)",
            true,
            false,
        )
        .is_match(url)
            && !super::js_regex(
                r"\.(png|jpe?g|gif|webp|avif|svg|bmp|ico)(\?|#|$)",
                true,
                false,
            )
            .is_match(url)
            && !opened.contains(&canon(url))
            && !shown.contains(&canon(url))
    })
    .collect::<Vec<_>>();
    let own = all
        .iter()
        .filter(|event| event["kind"] == "change")
        .map(|event| event.get("path"))
        .collect::<Vec<_>>();
    let mut corpus = String::new();
    for event in all {
        if !truthy(&event["text"])
            || corpus.encode_utf16().count() >= 1500000
            || (!writ
                && (event["kind"] == "change"
                    || (event["kind"] == "look" && own.contains(&event.get("path")))))
        {
            continue;
        }
        corpus.push('\n');
        corpus.push_str(&normal(&string(&event["text"])));
    }
    for text in given {
        corpus.push('\n');
        corpus.push_str(&normal(text));
    }
    let quotable = super::js_regex(
        r"^[ \t]*>[ \t]*\[![a-z]+\][^\n]*(?:\n[ \t]*>[^\n]*)*",
        true,
        true,
    )
    .replace_all(&said, " ")
    .into_owned();
    let mut parts = vec![];
    for paragraph in super::js_regex(r"\n\s*\n", false, false).split(&quotable) {
        let mut start = 0;
        for found in
            super::js_regex(r"\n[^\S\n]*(?:[-*•]|\d+[.)])\s", false, false).find_iter(paragraph)
        {
            parts.push(&paragraph[start..found.start()]);
            start = found.start() + 1;
        }
        parts.push(&paragraph[start..]);
    }
    let cited = parts
        .into_iter()
        .filter(|part| {
            super::js_regex(r"https?://\S", false, false).is_match(part)
                || super::js_regex(r"^\s*>", false, true).is_match(part)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let quoted = super::js_regex(
        r#"[“«"]([^”»"\n]{1,600})[”»"]|^\s*>\s*(.{1,600})$"#,
        false,
        true,
    )
    .captures_iter(&cited)
    .filter_map(|capture| capture.get(1).or_else(|| capture.get(2)))
    .filter(|found| (40..=600).contains(&found.as_str().encode_utf16().count()))
    .map(|m| crate::js_value::trim(m.as_str()).to_owned())
    .collect::<Vec<_>>();
    let quotes = unique(quoted)
        .into_iter()
        .filter(|quote| {
            normal(quote).encode_utf16().count() >= 40 && !corpus.contains(&normal(quote))
        })
        .map(|quote| {
            if quote.encode_utf16().count() > 120 {
                format!("{}…", super::prefix(&quote, 117))
            } else {
                quote
            }
        })
        .collect::<Vec<_>>();
    json!({"links":links,"quotes":quotes})
}
fn listed(values: &Value, most: usize) -> String {
    let values = array(values);
    let mut out = values
        .iter()
        .take(most)
        .map(|item| format!("“{}”", string(item)))
        .collect::<Vec<_>>()
        .join(", ");
    if values.len() > most {
        out.push_str(&format!(" and {} more", values.len() - most));
    }
    out
}
pub fn audit(journal: &Journal, answer: &str, given: &[String]) -> String {
    let found = sources(&journal.log, &[answer.into()], given, true);
    if array(&found["links"]).is_empty() && array(&found["quotes"]).is_empty() {
        return String::new();
    }
    let mut lines = vec![msg("audit", &[])];
    for (key, most) in [("links", 10), ("quotes", 6)] {
        if !array(&found[key]).is_empty() {
            lines.push(format!(
                "• {}",
                msg(
                    if key == "links" { "unopened" } else { "quotes" },
                    &[("list", listed(&found[key], most))]
                )
            ));
        }
    }
    lines.push(msg("auditEnd", &[]));
    lines.join("\n")
}
/// Callbacks are read-only, caller-owned and must stop/reap work when their
/// future is dropped. No callback is supplied by model JSON.
pub trait ProofIo: Sync {
    fn has(&self, _kind: &str) -> bool {
        false
    }
    fn call(
        &self,
        _kind: &str,
        _args: Value,
    ) -> impl std::future::Future<Output = anyhow::Result<Value>> + Send {
        async { Ok(Value::Null) }
    }
}
pub struct GateContext<'a> {
    pub last: bool,
    pub texts: &'a [String],
    pub given: &'a [String],
    pub vision: bool,
    pub cancel: &'a std::sync::atomic::AtomicBool,
    pub deadline: std::time::Instant,
}
impl GateContext<'_> {
    fn check(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.cancel.load(std::sync::atomic::Ordering::Acquire),
            "Plan proof cancelled"
        );
        anyhow::ensure!(
            std::time::Instant::now() < self.deadline,
            "Plan proof timed out"
        );
        Ok(())
    }
}
async fn io(
    host: &impl ProofIo,
    kind: &str,
    args: Value,
    context: &GateContext<'_>,
    fallback: Value,
) -> anyhow::Result<Value> {
    context.check()?;
    if !host.has(kind) {
        return Ok(fallback);
    }
    let future = host.call(kind, args);
    tokio::pin!(future);
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(10));
    loop {
        tokio::select! {value=&mut future=>{context.check()?;return Ok(match value{Ok(value)=>value,Err(error)if kind=="glimpse"=>json!({"ok":false,"error":error.to_string()}),Err(_)=>fallback})},_=tick.tick()=>context.check()?,}
    }
}
fn seq(event: &Value) -> u64 {
    event["seq"].as_u64().unwrap_or(0)
}
fn latest(events: &[Value]) -> Vec<Value> {
    let mut out = vec![];
    for event in events {
        if let Some(index) = out
            .iter()
            .position(|old: &Value| old.get("path") == event.get("path"))
        {
            out[index] = event.clone()
        } else {
            out.push(event.clone())
        }
    }
    out
}
fn standing(events: &[Value]) -> Vec<Value> {
    latest(events)
        .into_iter()
        .filter(|event| event["how"] != "removed")
        .collect()
}
fn file_names(events: &[Value]) -> String {
    let names = unique(events.iter().map(|event| base(&orstr(&event["shown"]))));
    let count = unique(events.iter().map(|event| orstr(&event["path"]))).len();
    format!(
        "{}{}",
        names.into_iter().take(4).collect::<Vec<_>>().join(", "),
        if count > 4 { "…" } else { "" }
    )
}
fn rise(by: &mut &'static str, level: &'static str) {
    let rank = |name: &str| {
        ["word", "seen", "judged", "check"]
            .iter()
            .position(|item| *item == name)
            .unwrap()
    };
    if rank(level) > rank(by) {
        *by = level
    }
}
pub async fn gate(
    journal: &mut Journal,
    n: &Value,
    context: GateContext<'_>,
    host: &impl ProofIo,
) -> anyhow::Result<Value> {
    context.check()?;
    let all = journal.log.clone();
    let step = all
        .iter()
        .filter(|event| seq(event) > journal.step)
        .cloned()
        .collect::<Vec<_>>();
    let key = string(n);
    let kept = journal.shown.get(&key).cloned().unwrap_or(Value::Null);
    let changes = step
        .iter()
        .filter(|event| event["kind"] == "change")
        .cloned()
        .collect::<Vec<_>>();
    let fresh = truthy(&kept) && !changes.iter().any(|event| seq(event) > seq(&kept));
    let changed_last = changes.iter().map(seq).max().unwrap_or(0);
    let told = |kind: &str| {
        (fresh && array(&kept["kinds"]).contains(&json!(kind)))
            || (kind != "browser"
                && journal
                    .seen
                    .get(kind)
                    .and_then(|value| value.get("seq"))
                    .and_then(Value::as_u64)
                    .is_some_and(|seq| seq >= changed_last))
    };
    let after = |at: u64, test: &dyn Fn(&Value) -> bool| {
        step.iter().any(|event| seq(event) > at && test(event))
    };
    let mut hard = Vec::<String>::new();
    let mut soft = Vec::<Value>::new();
    let mut images = vec![];
    let mut saw = vec![];
    let mut by = "word";
    let code = standing(
        &changes
            .iter()
            .filter(|event| pattern("code", &orstr(&event["path"])))
            .cloned()
            .collect::<Vec<_>>(),
    );
    let last_code = code.iter().map(seq).max().unwrap_or(0);
    let project = if code.is_empty() {
        json!({"checks":[],"tests":false})
    } else {
        io(
            host,
            "project",
            Value::Null,
            &context,
            json!({"checks":[],"tests":false}),
        )
        .await?
    };
    let project = if truthy(&project) {
        project
    } else {
        json!({"checks":[],"tests":false})
    };
    if !code.is_empty() {
        let checks = all
            .iter()
            .filter(|event| event["kind"] == "check")
            .collect::<Vec<_>>();
        let known = !array(&project["checks"]).is_empty() || !checks.is_empty();
        let ran = checks.iter().rfind(|event| seq(event) > last_code);
        if known {
            if let Some(ran) = ran {
                if !ran["code"].is_null() && ran["code"].as_f64() != Some(0.) {
                    hard.push(msg(
                        "failed",
                        &[
                            ("command", strval(ran.get("command"))),
                            ("code", strval(ran.get("code"))),
                        ],
                    ));
                } else {
                    rise(&mut by, "check");
                    saw.push(json!({"k":"check","command":ran["command"]}));
                }
            } else {
                let command = array(&project["checks"])
                    .first()
                    .map(string)
                    .or_else(|| checks.last().map(|event| orstr(&event["command"])))
                    .unwrap_or_default();
                hard.push(
                    msg(
                        "stale",
                        &[("files", file_names(&code)), ("command", command)],
                    )
                    .replace("the project's check ()", "its check again"),
                );
            }
        } else if after(last_code, &|event| {
            (event["kind"] == "ran" && event["code"].as_f64() == Some(0.))
                || event["kind"] == "look"
                || (event["kind"] == "page" && truthy(&event["ok"]))
        }) {
            rise(&mut by, "seen");
            saw.push(json!({"k":"ran"}));
        } else if !told("code") {
            soft.push(json!({"kind":"code","text":msg("unseen",&[("files",file_names(&code))])}));
        }
        let made = code
            .iter()
            .filter(|event| !pattern("test", &orstr(&event["path"])))
            .cloned()
            .collect::<Vec<_>>();
        let lines = made
            .iter()
            .map(|event| crate::js_value::numeric(event.get("lines")).unwrap_or(0.))
            .sum::<f64>();
        if truthy(&project["tests"])
            && !made.is_empty()
            && !code
                .iter()
                .any(|event| pattern("test", &orstr(&event["path"])))
            && (lines >= 30.
                || made
                    .iter()
                    .any(|event| event["how"] == "added" && event["by"] == "tool"))
            && !told("tests")
        {
            soft.push(json!({"kind":"tests","text":msg("tests",&[("files",file_names(&made))])}));
        }
    } else if let Some(ran) = step.iter().rfind(|event| event["kind"] == "check")
        && ran["code"].as_f64() == Some(0.)
    {
        rise(&mut by, "check");
        saw.push(json!({"k":"check","command":ran["command"]}));
    }
    let shifted = changes
        .iter()
        .filter(|event| event["by"] == "command")
        .cloned()
        .collect::<Vec<_>>();
    let moved = moves(&shifted);
    let docs = standing(
        &changes
            .iter()
            .filter(|event| {
                pattern("doc", &orstr(&event["path"]))
                    && !pattern("chores", &orstr(&event["path"]))
                    && !array(&moved["to"]).contains(&event["path"])
            })
            .cloned()
            .collect::<Vec<_>>(),
    );
    for doc in docs.iter().skip(docs.len().saturating_sub(3)) {
        let path = orstr(&doc["path"]);
        let kind = format!("doc:{path}");
        let name = base(&orstr(&doc["shown"]));
        if after(seq(doc), &|event| {
            event["kind"] == "look" && event["path"] == doc["path"]
        }) {
            rise(&mut by, "seen");
            saw.push(json!({"k":"read","file":name}));
            continue;
        }
        if told(&kind) {
            rise(&mut by, "seen");
            saw.push(json!({"k":"shown","file":name}));
            continue;
        }
        let facts = io(host, "facts", doc["path"].clone(), &context, Value::Null).await?;
        if !truthy(&facts) {
            continue;
        }
        if facts["exists"] == false {
            soft.push(json!({"kind":kind,"text":msg("gone",&[("shown",orstr(&doc["shown"]))])}));
            continue;
        }
        soft.push(json!({"kind":kind,"text":msg("doc",&[("shown",orstr(&doc["shown"])),("facts",describe(&facts))])}));
        if context.vision && path.to_lowercase().ends_with(".pdf") {
            let result = io(host, "pdf", doc["path"].clone(), &context, Value::Null).await?;
            images.extend_from_slice(array(&result["images"]));
        }
    }
    if !shifted.is_empty() {
        let ends = latest(&shifted);
        let removed = ends
            .iter()
            .filter(|event| {
                event["how"] == "removed"
                    && !array(&moved["from"]).contains(&event["path"])
                    && !all.iter().any(|other| {
                        other["path"] == event["path"]
                            && seq(other) < seq(event)
                            && other["kind"] == "change"
                            && other["how"] == "added"
                    })
            })
            .cloned()
            .collect::<Vec<_>>();
        let counts = json!({"k":"files","added":ends.iter().filter(|event|event["how"]=="added"&&!array(&moved["to"]).contains(&event["path"])).count(),"moved":array(&moved["from"]).len(),"changed":ends.iter().filter(|event|event["how"]=="changed").count(),"removed":removed.len()});
        saw.push(counts.clone());
        if !removed.is_empty() && !told("removed") {
            let more = removed.len().saturating_sub(10);
            let text = msg(
                "removed",
                &[
                    (
                        "list",
                        removed
                            .iter()
                            .take(10)
                            .map(|event| orstr(&event["shown"]))
                            .collect::<Vec<_>>()
                            .join(", "),
                    ),
                    ("more", more.to_string()),
                    ("added", string(&counts["added"])),
                    ("moved", string(&counts["moved"])),
                    ("changed", string(&counts["changed"])),
                ],
            );
            soft.push(json!({"kind":"removed","text":if more==0{text.replace(" and 0 more","")}else{text}}));
        }
        if after(seq(shifted.last().unwrap()), &|event| {
            event["kind"] == "look" && truthy(&event["folder"])
        }) {
            rise(&mut by, "seen");
        }
    }
    let opened = step
        .iter()
        .filter(|event| event["kind"] == "opened")
        .collect::<Vec<_>>();
    if !opened.is_empty() {
        rise(&mut by, "seen");
        saw.push(json!({"k":"opened","count":unique(opened.iter().map(|event|canon(&orstr(&event["url"])))).len()}));
    }
    let pages = step
        .iter()
        .filter(|event| event["kind"] == "page")
        .collect::<Vec<_>>();
    if let Some(last) = pages.last() {
        if !truthy(&last["ok"]) {
            if !told("browser") {
                soft.push(json!({"kind":"browser","text":msg("browser",&[("action",orstr(&last["action"])),("said",if truthy(&last["said"]){string(&last["said"])}else{"an error".into()})])}));
            }
        } else {
            rise(&mut by, "seen");
            saw.push(json!({"k":"page","title":if truthy(&last["title"]){last["title"].clone()}else{last["url"].clone()}}));
        }
    }
    let web = standing(
        &changes
            .iter()
            .filter(|event| pattern("web", &orstr(&event["path"])))
            .cloned()
            .collect::<Vec<_>>(),
    );
    let ports = if !code.is_empty()
        || !web.is_empty()
        || step.iter().any(|event| event["kind"] == "server")
    {
        io(host, "servers", Value::Null, &context, json!([])).await?
    } else {
        json!([])
    };
    let ended = pages
        .iter()
        .rfind(|event| {
            truthy(&event["ok"])
                && super::js_regex(
                    r"^(file:|https?://(localhost|127\.0\.0\.1|\[::1\]))",
                    true,
                    false,
                )
                .is_match(&orstr(&event["url"]))
        })
        .map(|event| orstr(&event["url"]))
        .unwrap_or_default();
    let html = web
        .iter()
        .rfind(|event| super::js_regex(r"\.html?$", true, false).is_match(&orstr(&event["path"])));
    let target = if let Some(port) = array(&ports).first() {
        format!("http://localhost:{}/", string(port))
    } else if !web.is_empty() {
        if !ended.is_empty() {
            ended
        } else {
            html.map(|event| file_url(&event["path"]))
                .unwrap_or_default()
        }
    } else {
        String::new()
    };
    let where_ = if let Some(port) = array(&ports).first() {
        format!("localhost:{}", string(port))
    } else if target.to_lowercase().starts_with("file:") {
        if let Some(shown) = html
            .map(|event| orstr(&event["shown"]))
            .filter(|shown| !shown.is_empty())
        {
            shown
        } else {
            base(&decode_uri(
                &super::js_regex(r"^file:/+", true, false).replace(&target, ""),
            )?)
        }
    } else {
        target.clone()
    };
    let mut site = Value::Null;
    if !target.is_empty() && host.has("glimpse") && !told("site") {
        let look = io(
            host,
            "glimpse",
            json!({"url":target,"shots":!web.is_empty()&&context.vision}),
            &context,
            Value::Null,
        )
        .await?;
        if !truthy(&look["ok"]) {
            hard.push(msg(
                "down",
                &[
                    ("where", where_.clone()),
                    (
                        "why",
                        if truthy(&look["error"]) {
                            string(&look["error"])
                        } else {
                            "it did not load".into()
                        },
                    ),
                ],
            ));
        } else {
            rise(&mut by, "seen");
            site = json!({"k":"site","errors":array(&look["errors"]).len(),"shots":!array(&look["shots"]).is_empty()});
            saw.push(site.clone());
            let mut extra = vec![];
            if !array(&look["errors"]).is_empty() {
                extra.push(msg(
                    "console",
                    &[
                        ("where", where_.clone()),
                        (
                            "errors",
                            array(&look["errors"])
                                .iter()
                                .take(6)
                                .map(string)
                                .collect::<Vec<_>>()
                                .join(" | "),
                        ),
                    ],
                ));
            }
            if !array(&look["shots"]).is_empty() {
                extra.push(msg("shots", &[("where", where_)]));
                images.extend_from_slice(array(&look["shots"]));
            }
            if !extra.is_empty() {
                soft.push(json!({"kind":"site","text":extra.join("\n")}));
            }
        }
    } else if !target.is_empty() && told("site") {
        rise(&mut by, "seen");
        let was = kept
            .get("site")
            .filter(|v| truthy(v))
            .or_else(|| journal.seen.get("site").and_then(|v| v.get("site")));
        if let Some(was) = was.filter(|v| truthy(v)) {
            saw.push(was.clone());
        }
    }
    if context.last {
        let made = standing(
            &all.iter()
                .filter(|event| {
                    event["kind"] == "change"
                        && pattern("doc", &orstr(&event["path"]))
                        && !pattern("chores", &orstr(&event["path"]))
                })
                .cloned()
                .collect::<Vec<_>>(),
        );
        let mut read = vec![];
        for doc in made.iter().skip(made.len().saturating_sub(3)) {
            let facts = io(host, "facts", doc["path"].clone(), &context, Value::Null).await?;
            if truthy(&facts["exists"]) && truthy(&facts["text"]) {
                read.push(json!({"shown":doc["shown"],"facts":facts}));
            }
        }
        let mut texts = context.texts.to_vec();
        texts.extend(read.iter().map(|doc| string(&doc["facts"]["text"])));
        let found = sources(&all, &texts, context.given, false);
        for (kind, most) in [("links", 10), ("quotes", 6)] {
            if !array(&found[kind]).is_empty() && !told(kind) {
                soft.push(json!({"kind":kind,"text":msg(if kind=="links"{"unopened"}else{"quotes"},&[("list",listed(&found[kind],most))])}));
            }
        }
        let wrote = all
            .iter()
            .any(|event| event["kind"] == "change" && pattern("code", &orstr(&event["path"])));
        if !wrote && !read.is_empty() && host.has("judge") && !told("judge") {
            let verdict = io(host, "judge", json!(read), &context, Value::Null).await?;
            if !array(&verdict["unmet"]).is_empty() {
                soft.push(json!({"kind":"judge","text":msg("judge",&[("list",array(&verdict["unmet"]).iter().take(6).map(string).collect::<Vec<_>>().join("; "))])}));
            } else if truthy(&verdict) {
                rise(&mut by, "judged");
                saw.push(json!({"k":"judged"}));
            }
        }
    }
    context.check()?;
    if hard.is_empty() && soft.is_empty() {
        return Ok(json!({"by":by,"saw":short(&saw)}));
    }
    if !journal.seen.is_object() {
        journal.seen = json!({})
    }
    if !journal.shown.is_object() {
        journal.shown = json!({})
    }
    for item in &soft {
        journal.seen[item["kind"].as_str().unwrap()] = json!({"seq":journal.seq,"site":if item["kind"]=="site"{site.clone()}else{Value::Null}});
    }
    let mut kinds = if fresh {
        array(&kept["kinds"]).iter().map(string).collect::<Vec<_>>()
    } else {
        vec![]
    };
    kinds.extend(soft.iter().map(|item| string(&item["kind"])));
    journal.shown[&key] = json!({"seq":journal.seq,"kinds":unique(kinds),"site":if truthy(&site){site}else if fresh{kept["site"].clone()}else{Value::Null}});
    let bullets = |items: &[String]| {
        items
            .iter()
            .map(|item| format!("• {item}"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let soft = soft
        .iter()
        .map(|item| string(&item["text"]))
        .collect::<Vec<_>>();
    let number = string(n);
    let text = if !hard.is_empty() {
        format!(
            "{}\n{}{}",
            msg("must", &[("n", number)]),
            bullets(&hard),
            if soft.is_empty() {
                String::new()
            } else {
                format!("\n\n{}\n{}", msg("also", &[]), bullets(&soft))
            }
        )
    } else {
        format!("{}\n{}", msg("look", &[("n", number)]), bullets(&soft))
    };
    Ok(json!({"refuse":text,"images":images}))
}
