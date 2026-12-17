//! Agent Skills discovery and reviewed, atomic installation in the original format.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const FILE: &str = "SKILL.md";
const MARK: &str = ".openghost.json";
const MAX_FILES: usize = 400;
const MAX_BYTES: usize = 40 * 1024 * 1024;
const MAX_FILE: usize = 12 * 1024 * 1024;
const MAX_BODY: usize = 200 * 1024;
const EXPIRES: Duration = Duration::from_secs(30 * 60);
const SKIP: [&str; 6] = [
    ".git",
    "node_modules",
    "__pycache__",
    ".venv",
    ".DS_Store",
    "__MACOSX",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub description: String,
    pub compatibility: String,
    pub license: String,
    pub dir: PathBuf,
    pub file: PathBuf,
    pub scripts: bool,
    pub source: String,
    pub from: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct Document {
    #[serde(flatten)]
    pub skill: Skill,
    pub body: String,
    pub files: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Prepared {
    pub token: String,
    pub skill: Value,
}
#[derive(Debug)]
pub struct Choices {
    pub choices: Vec<String>,
}
impl std::fmt::Display for Choices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "This link contains several skills. Choose one by name: {}",
            self.choices.join(", ")
        )
    }
}
impl std::error::Error for Choices {}

/// Lenient YAML subset used by desktop/skills.js, including folded/literal blocks and metadata.
pub fn frontmatter(text: &str) -> Option<(BTreeMap<String, Value>, String)> {
    let text = text
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let lines: Vec<_> = text.split('\n').collect();
    if lines.first()?.trim_end() != "---" {
        return None;
    }
    let end = (1..lines.len()).find(|&i| lines[i].trim_end() == "---")?;
    let mut head = BTreeMap::new();
    let mut i = 1;
    while i < end {
        let line = lines[i];
        i += 1;
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        if key.is_empty()
            || !key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            || (!rest.is_empty() && !rest.starts_with(char::is_whitespace))
        {
            continue;
        }
        let rest = rest.trim();
        let block = rest.starts_with(['|', '>'])
            && rest[1..]
                .chars()
                .all(|c| c.is_ascii_digit() || c == '+' || c == '-');
        let value = if block || rest.is_empty() {
            let start = i;
            while i < end
                && (lines[i].starts_with(char::is_whitespace) || lines[i].trim().is_empty())
            {
                i += 1;
            }
            let mut under = lines[start..i].to_vec();
            while under.last().is_some_and(|s| s.trim().is_empty()) {
                under.pop();
            }
            let indent = under
                .iter()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.chars().take_while(|c| c.is_whitespace()).count())
                .min()
                .unwrap_or(0);
            let body: Vec<String> = under
                .iter()
                .map(|s| s.chars().skip(indent).collect())
                .collect();
            if block {
                let joined = if rest.starts_with('|') {
                    body.join("\n")
                } else {
                    let mut joined = String::new();
                    for (index, line) in body.iter().enumerate() {
                        if index > 0 {
                            joined.push(if !line.is_empty() && !body[index - 1].is_empty() {
                                ' '
                            } else {
                                '\n'
                            });
                        }
                        joined.push_str(line);
                    }
                    joined
                };
                json!(joined)
            } else if !body.is_empty()
                && body.iter().filter(|s| !s.trim().is_empty()).all(|s| {
                    s.split_once(':').is_some_and(|(key, _)| {
                        !key.is_empty()
                            && key
                                .chars()
                                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                    })
                })
            {
                Value::Object(
                    body.iter()
                        .filter_map(|s| s.split_once(':'))
                        .map(|(key, value)| (key.trim().into(), json!(unquote(value))))
                        .collect(),
                )
            } else {
                json!(body.join(" ").trim())
            }
        } else {
            json!(unquote(rest))
        };
        head.insert(key.into(), value);
    }
    Some((head, lines[end + 1..].join("\n").trim().into()))
}
fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.starts_with('"') && value.ends_with('"') && value.len() > 1 {
        serde_json::from_str::<String>(value).unwrap_or_else(|_| value[1..value.len() - 1].into())
    } else if value.starts_with('\'') && value.ends_with('\'') && value.len() > 1 {
        value[1..value.len() - 1].replace("''", "'")
    } else {
        value.into()
    }
}
fn limited(text: &str, count: usize) -> String {
    let mut units = 0;
    text.chars()
        .take_while(|ch| {
            units += ch.len_utf16();
            units <= count
        })
        .collect()
}
fn describe(text: &str, folder: &str) -> Option<(String, String, String, String)> {
    let (head, _) = frontmatter(text)?;
    let description = head
        .get("description")?
        .as_str()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if description.is_empty() {
        return None;
    }
    let named = head
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    Some((
        limited(if named.is_empty() { folder } else { named }, 64),
        limited(&description, 1024),
        limited(
            head.get("compatibility")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim(),
            500,
        ),
        limited(
            head.get("license")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim(),
            200,
        ),
    ))
}
fn safe_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 64 {
            break;
        }
    }
    out.trim_end_matches('-').into()
}
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map(|(p, _)| p).unwrap_or("")
}
fn safe_relative(name: &str) -> Result<String> {
    let name = name.replace('\\', "/");
    if name.is_empty()
        || name.starts_with('/')
        || name.contains('\0')
        || name.contains(':')
        || name.split('/').any(|p| p == ".." || p == ".")
    {
        bail!("Archive contains an unsafe path");
    }
    if Path::new(&name)
        .components()
        .any(|p| !matches!(p, Component::Normal(_)))
    {
        bail!("Archive path escapes the skill");
    }
    Ok(name)
}
fn has_program(path: &str) -> bool {
    path.starts_with("scripts/")
        || path.rsplit_once('.').is_some_and(|(_, ext)| {
            [
                "py", "sh", "bash", "zsh", "js", "mjs", "cjs", "ts", "ps1", "psm1", "bat", "cmd",
                "exe", "rb", "pl", "php", "jar",
            ]
            .contains(&ext.to_lowercase().as_str())
        })
}

pub fn mentions(text: &str, available: &[Skill]) -> Vec<String> {
    let mut out = Vec::new();
    let mut before = None;
    for (at, ch) in text.char_indices() {
        if ch == '/' && before.is_none_or(|c: char| c.is_whitespace() || c == '(') {
            let rest = &text[at + 1..];
            let length = rest
                .bytes()
                .take_while(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
                .count();
            if (1..=64).contains(&length) {
                let name = &rest[..length];
                let after = rest[length..].chars().next();
                if name.as_bytes()[0].is_ascii_alphanumeric()
                    && after.is_none_or(|c| c.is_whitespace() || ".,;:!?)".contains(c))
                    && available.iter().any(|s| s.name == name)
                    && !out.iter().any(|s| s == name)
                {
                    out.push(name.into());
                }
            }
        }
        before = Some(ch);
    }
    out
}
pub(crate) fn with_instructions(message: &Value, mut content: Value) -> Value {
    if let Some(instructions) = message["nativeSkillInstructions"]
        .as_str()
        .filter(|s| !s.is_empty())
    {
        if let Some(parts) = content.as_array_mut() {
            parts.push(json!({"type":"text","text":instructions}));
        } else {
            content = json!(format!(
                "{}\n\n{instructions}",
                content.as_str().unwrap_or_default()
            ));
        }
    }
    content
}

impl Document {
    pub fn instructions(&self) -> String {
        let name = self
            .skill
            .name
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;");
        let resources = self
            .files
            .iter()
            .map(|file| {
                format!(
                    "  <file>{}</file>",
                    file.replace('&', "&amp;").replace('<', "&lt;")
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        format!(
            "<skill_content name=\"{name}\">\n{}\n\nSkill directory: {}\nRelative paths in this skill are relative to the skill directory.{}{}\n</skill_content>",
            self.body,
            self.skill.dir.display(),
            if self.skill.compatibility.is_empty() {
                String::new()
            } else {
                format!("\nIt says it needs: {}", self.skill.compatibility)
            },
            if resources.is_empty() {
                String::new()
            } else {
                format!("\n<skill_resources>\n{resources}\n</skill_resources>")
            }
        )
    }
}

impl Skills {
    pub fn prepare_turn(
        &self,
        messages: &mut [Value],
        system: &mut String,
        cwd: Option<&Path>,
        include_catalog: bool,
    ) -> Result<bool> {
        let available = self.list(cwd)?;
        if include_catalog && !available.is_empty() {
            system.push_str("\n\nAvailable skills (use read_skill and read_skill_file to read instructions and resources):\n");
            for skill in &available {
                system.push_str(&format!(
                    "- {}: {}{}\n",
                    skill.name,
                    skill.description,
                    if skill.from == "project" {
                        " (this project's own)"
                    } else {
                        ""
                    }
                ));
            }
        }
        let Some(message) = messages
            .iter_mut()
            .rfind(|message| message["role"] == "user")
        else {
            return Ok(false);
        };
        if message["nativeSkillInstructions"].is_string() {
            return Ok(false);
        }
        let text = message["text"]
            .as_str()
            .or_else(|| message["content"].as_str())
            .unwrap_or_default();
        let selected = mentions(text, &available);
        let mut blocks = Vec::new();
        for name in selected {
            if let Some(document) = self.read(&name, cwd)? {
                blocks.push(document.instructions());
            }
        }
        if blocks.is_empty() {
            return Ok(false);
        }
        message["nativeSkillInstructions"] = json!(blocks.join("\n\n"));
        Ok(true)
    }
    pub fn read_resource(&self, name: &str, path: &str, cwd: Option<&Path>) -> Result<String> {
        let skill = self
            .list(cwd)?
            .into_iter()
            .find(|s| s.name == name)
            .context("Skill does not exist")?;
        let relative = safe_relative(path)?;
        let root = fs::canonicalize(skill.dir)?;
        let file = fs::canonicalize(root.join(relative))?;
        if !file.starts_with(&root) || self.denied(&file) {
            bail!("Skill resource escapes its directory or is private");
        }
        let bytes = read_limit(&file, MAX_BODY)?;
        String::from_utf8(bytes).context("Skill resource is not UTF-8 text")
    }
}
fn read_limit(path: &Path, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max {
        bail!("Skill file exceeds its size limit");
    }
    Ok(bytes)
}

struct Staged {
    fresh: PathBuf,
    target: PathBuf,
    had: bool,
    created: Instant,
}
struct Inner {
    staged: Mutex<BTreeMap<String, Staged>>,
    writes: Mutex<()>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        if let Ok(staged) = self.staged.get_mut() {
            for entry in staged.values() {
                let _ = fs::remove_dir_all(&entry.fresh);
            }
        }
    }
}
#[derive(Clone)]
pub struct Skills {
    home: PathBuf,
    chats: PathBuf,
    private: Vec<PathBuf>,
    inner: Arc<Inner>,
}
impl Skills {
    pub fn new(home: PathBuf, chats: PathBuf, private: Vec<PathBuf>) -> Self {
        Self {
            home,
            chats,
            private,
            inner: Arc::new(Inner {
                staged: Mutex::new(BTreeMap::new()),
                writes: Mutex::new(()),
            }),
        }
    }
    pub fn installed(&self) -> PathBuf {
        self.home.join(".agents/skills")
    }
    fn denied(&self, path: &Path) -> bool {
        fs::canonicalize(path).ok().is_some_and(|path| {
            self.private
                .iter()
                .filter_map(|root| fs::canonicalize(root).ok())
                .any(|root| path.starts_with(root))
        })
    }
    pub fn list(&self, cwd: Option<&Path>) -> Result<Vec<Skill>> {
        let mut roots = Vec::new();
        if let Some(cwd) = cwd.filter(|p| {
            p.is_absolute() && *p != self.home && !p.starts_with(&self.chats) && !self.denied(p)
        }) {
            for sub in [".agents/skills", ".claude/skills"] {
                roots.push((cwd.join(sub), "project"));
            }
        }
        roots.extend([
            (self.installed(), "agents"),
            (self.home.join(".claude/skills"), "claude"),
        ]);
        let mut found = BTreeMap::new();
        for (root, from) in roots {
            let mut entries = match fs::read_dir(root) {
                Ok(entries) => entries.filter_map(|e| e.ok()).collect::<Vec<_>>(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            };
            entries.sort_by_key(|entry| entry.file_name());
            for entry in entries {
                if entry.file_name().to_string_lossy().starts_with('.') || !entry.path().is_dir() {
                    continue;
                }
                if let Some(skill) = self.load(&entry.path(), from)? {
                    found.entry(skill.name.clone()).or_insert(skill);
                }
            }
        }
        Ok(found.into_values().collect())
    }
    fn load(&self, dir: &Path, from: &str) -> Result<Option<Skill>> {
        let file = dir.join(FILE);
        if self.denied(&file) {
            return Ok(None);
        }
        let bytes = match read_limit(&file, MAX_FILE) {
            Ok(bytes) => bytes,
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound) =>
            {
                return Ok(None);
            }
            Err(error) => return Err(error),
        };
        let text = String::from_utf8_lossy(&bytes);
        let folder = dir.file_name().unwrap_or_default().to_string_lossy();
        let Some((name, description, compatibility, license)) = describe(&text, &folder) else {
            return Ok(None);
        };
        let source = read_limit(&dir.join(MARK), 64 * 1024)
            .ok()
            .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
            .and_then(|v| v["source"].as_str().map(str::to_owned))
            .unwrap_or_default();
        let scripts = fs::read_dir(dir.join("scripts")).is_ok_and(|mut entries| {
            entries.any(|e| e.is_ok_and(|e| !e.file_name().to_string_lossy().starts_with('.')))
        });
        Ok(Some(Skill {
            name,
            description,
            compatibility,
            license,
            dir: dir.into(),
            file,
            scripts,
            source,
            from: from.into(),
        }))
    }
    pub fn read(&self, name: &str, cwd: Option<&Path>) -> Result<Option<Document>> {
        let Some(skill) = self.list(cwd)?.into_iter().find(|s| s.name == name) else {
            return Ok(None);
        };
        let bytes = read_limit(&skill.file, MAX_FILE)?;
        let source = String::from_utf8_lossy(&bytes);
        let mut body = frontmatter(&source)
            .map(|(_, body)| body)
            .unwrap_or_else(|| source.into_owned());
        if body.chars().count() > MAX_BODY {
            body = limited(&body, MAX_BODY);
            body.push_str("\n[… the rest of SKILL.md was cut: read it from the file itself]");
        }
        let mut files = Vec::new();
        self.resources(&skill.dir, &skill.dir, 0, &mut files)?;
        Ok(Some(Document { skill, body, files }))
    }
    fn resources(&self, root: &Path, at: &Path, depth: u8, out: &mut Vec<String>) -> Result<()> {
        if depth > 4 || out.len() >= 80 {
            return Ok(());
        }
        let mut entries = fs::read_dir(at)?.collect::<std::result::Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || SKIP.contains(&name.as_ref()) || self.denied(&entry.path())
            {
                continue;
            }
            let kind = entry.file_type()?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                self.resources(root, &entry.path(), depth + 1, out)?;
            } else if entry.path() != root.join(FILE) && kind.is_file() {
                out.push(
                    entry
                        .path()
                        .strip_prefix(root)?
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
            if out.len() >= 80 {
                break;
            }
        }
        Ok(())
    }
    pub fn prepare(&self, url: &str, want: &str) -> Result<Prepared> {
        let url = checked_url(url)?;
        let want = safe_name(want);
        let (files, folder, source) = if let Some(hub) = github(&url) {
            fetch_github(hub, &want)?
        } else {
            let data = download(url.as_str())?;
            let archive = url.path().to_lowercase().ends_with(".zip")
                || url.path().to_lowercase().ends_with(".skill")
                || data.starts_with(b"PK\x03\x04");
            if archive {
                let fallback = file_name(url.path())
                    .rsplit_once('.')
                    .map(|(s, _)| s)
                    .unwrap_or("skill");
                let (files, folder) = select_archive(unzip(&data)?, fallback, &want)?;
                (files, folder, url.to_string())
            } else {
                (
                    BTreeMap::from([(FILE.into(), data)]),
                    file_name(parent(url.path())).to_owned(),
                    url.to_string(),
                )
            }
        };
        self.stage(files, &folder, &source)
    }
    /// Stage already fetched bytes; also allows deterministic offline/archive characterization.
    pub fn stage(
        &self,
        files: BTreeMap<String, Vec<u8>>,
        fallback: &str,
        source: &str,
    ) -> Result<Prepared> {
        if files.len() > MAX_FILES {
            bail!("This skill has more than {MAX_FILES} files");
        }
        let total: usize = files.values().map(Vec::len).sum();
        if total > MAX_BYTES || files.values().any(|v| v.len() > MAX_FILE) {
            bail!("Skill exceeds its file or total size limit");
        }
        let mut targets = BTreeSet::new();
        for name in files.keys() {
            if !targets.insert(safe_relative(name)?) {
                bail!("Skill contains duplicate normalized paths");
            }
        }
        let text = std::str::from_utf8(
            files
                .get(FILE)
                .context("There is no SKILL.md in this skill")?,
        )?;
        let (name, description, compatibility, license) =
            describe(text, fallback).context("SKILL.md needs a description and a usable name")?;
        let folder = safe_name(&name);
        if folder.is_empty() {
            bail!("This skill has no usable folder name");
        }
        let root = self.installed();
        fs::create_dir_all(&root)?;
        let target = root.join(&folder);
        let had = check_owned(&target)?;
        let token = uuid::Uuid::new_v4().to_string();
        let fresh = root.join(format!(".{folder}.{token}"));
        fs::create_dir(&fresh)?;
        let write = (|| -> Result<()> {
            for (name, bytes) in &files {
                let to = fresh.join(safe_relative(name)?);
                fs::create_dir_all(to.parent().context("Skill path has no parent")?)?;
                fs::write(to, bytes)?;
            }
            fs::write(
                fresh.join(MARK),
                serde_json::to_vec_pretty(
                    &json!({"source":source,"added":chrono::Utc::now().timestamp_millis()}),
                )?,
            )?;
            Ok(())
        })();
        if let Err(error) = write {
            let _ = fs::remove_dir_all(&fresh);
            return Err(error);
        }
        let mut staged = self
            .inner
            .staged
            .lock()
            .map_err(|_| anyhow::anyhow!("Skill staging is unavailable"))?;
        if staged.len() >= 10 {
            let _ = fs::remove_dir_all(&fresh);
            bail!("Review or discard the skills already waiting before adding another");
        }
        staged.insert(
            token.clone(),
            Staged {
                fresh,
                target,
                had,
                created: Instant::now(),
            },
        );
        drop(staged);
        let weak = Arc::downgrade(&self.inner);
        let expires = token.clone();
        std::thread::spawn(move || {
            std::thread::sleep(EXPIRES);
            if let Some(inner) = weak.upgrade()
                && let Ok(mut staged) = inner.staged.lock()
                && let Some(entry) = staged.remove(&expires)
            {
                let _ = fs::remove_dir_all(entry.fresh);
            }
        });
        let list: Vec<_> = files
            .keys()
            .filter(|name| name.as_str() != FILE)
            .cloned()
            .collect();
        let body = frontmatter(text).map(|(_, body)| body).unwrap_or_default();
        Ok(Prepared {
            token,
            skill: json!({"name":name,"description":description,"compatibility":compatibility,"license":license,"folder":folder,"updated":had,"bytes":total,"files":list.iter().take(80).collect::<Vec<_>>(),"count":list.len(),"scripts":list.iter().filter(|name|has_program(name)).collect::<Vec<_>>(),"source":source,"body":limited(&body,1600)}),
        })
    }
    pub fn discard(&self, token: &str) -> Result<bool> {
        let entry = self
            .inner
            .staged
            .lock()
            .map_err(|_| anyhow::anyhow!("Skill staging is unavailable"))?
            .remove(token);
        if let Some(entry) = entry {
            fs::remove_dir_all(entry.fresh)?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    pub fn commit(&self, token: &str) -> Result<Skill> {
        let _guard = self
            .inner
            .writes
            .lock()
            .map_err(|_| anyhow::anyhow!("Skill installation is unavailable"))?;
        let entry = self
            .inner
            .staged
            .lock()
            .map_err(|_| anyhow::anyhow!("Skill staging is unavailable"))?
            .remove(token)
            .context("This skill is no longer waiting; add it again")?;
        let result = (|| -> Result<Skill> {
            if entry.created.elapsed() >= EXPIRES {
                bail!("This skill is no longer waiting; add it again");
            }
            let had = check_owned(&entry.target)?;
            if !entry.had && had {
                bail!(
                    "A skill with this name was installed while this preview was open; add it again"
                );
            }
            let backup = entry
                .target
                .with_file_name(format!(".old.{}", uuid::Uuid::new_v4()));
            if had {
                fs::rename(&entry.target, &backup)?;
            }
            if let Err(error) = fs::rename(&entry.fresh, &entry.target) {
                if had {
                    let _ = fs::rename(&backup, &entry.target);
                }
                return Err(error.into());
            }
            if had {
                fs::remove_dir_all(backup)?;
            }
            self.load(&entry.target, "agents")?
                .context("Installed skill could not be read")
        })();
        if result.is_err() {
            let _ = fs::remove_dir_all(entry.fresh);
        }
        result
    }
}

fn check_owned(target: &Path) -> Result<bool> {
    match fs::symlink_metadata(target) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                bail!("The destination exists and is not an owned skill directory");
            }
            let marker = target.join(MARK);
            if fs::symlink_metadata(&marker).is_ok_and(|m| m.file_type().is_symlink()) {
                bail!("Skill ownership marker is a symbolic link");
            }
            let marker: Value = serde_json::from_slice(&read_limit(&marker, 64 * 1024).context(
                "This existing skill was not installed by Scoria and will be left alone",
            )?)?;
            if !marker.is_object() {
                bail!("This existing skill is not managed by Scoria");
            }
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn checked_url(url: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(url.trim()).context("A skill needs an HTTP(S) link")?;
    if !["http", "https"].contains(&url.scheme())
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        bail!("Skill links must be HTTP(S) without embedded credentials");
    }
    Ok(url)
}
fn download(url: &str) -> Result<Vec<u8>> {
    let url = checked_url(url)?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5
                || !["http", "https"].contains(&attempt.url().scheme())
                || !attempt.url().username().is_empty()
                || attempt.url().password().is_some()
            {
                attempt.stop()
            } else {
                attempt.follow()
            }
        }))
        .user_agent("Scoria/1.6.2")
        .build()?;
    let response = client
        .get(url)
        .header("Accept", "application/vnd.github+json, */*")
        .send()?;
    let status = response.status();
    if !status.is_success() {
        bail!("Skill download returned HTTP {}", status.as_u16());
    }
    if response
        .content_length()
        .is_some_and(|n| n > MAX_BYTES as u64)
    {
        bail!("Skill download exceeds 40 MiB");
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_BYTES {
        bail!("Skill download exceeds 40 MiB");
    }
    Ok(bytes)
}
struct Github {
    owner: String,
    repo: String,
    rest: String,
}
fn github(url: &reqwest::Url) -> Option<Github> {
    let host = url.host_str()?.to_lowercase();
    let decoded = percent_encoding::percent_decode_str(url.path())
        .decode_utf8()
        .ok()?;
    let parts: Vec<_> = decoded.split('/').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let rest = if matches!(host.as_str(), "github.com" | "www.github.com") {
        if parts.len() >= 4 && matches!(parts[2], "tree" | "blob") {
            parts[3..].join("/")
        } else {
            String::new()
        }
    } else if host == "raw.githubusercontent.com" {
        parts.get(2..)?.join("/")
    } else {
        return None;
    };
    Some(Github {
        owner: parts[0].into(),
        repo: parts[1].trim_end_matches(".git").into(),
        rest,
    })
}
fn url_segment(text: &str) -> String {
    let mut url = reqwest::Url::parse("https://placeholder.invalid").expect("constant URL");
    url.path_segments_mut().expect("constant base").push(text);
    url.path().trim_start_matches('/').into()
}
fn fetch_github(hub: Github, want: &str) -> Result<(BTreeMap<String, Vec<u8>>, String, String)> {
    let api = format!(
        "https://api.github.com/repos/{}/{}",
        url_segment(&hub.owner),
        url_segment(&hub.repo)
    );
    let parts: Vec<_> = hub.rest.split('/').filter(|s| !s.is_empty()).collect();
    let tries = if parts.is_empty() {
        let meta: Value = serde_json::from_slice(&download(&api)?)?;
        vec![(
            meta["default_branch"]
                .as_str()
                .context("Repository has no default branch")?
                .to_owned(),
            String::new(),
        )]
    } else {
        (1..=parts.len())
            .map(|n| (parts[..n].join("/"), parts[n..].join("/")))
            .collect()
    };
    let mut selected = None;
    for (reference, mut sub) in tries {
        let response = download(&format!(
            "{api}/git/trees/{}?recursive=1",
            url_segment(&reference)
        ));
        match response {
            Ok(bytes) => {
                let tree: Value = serde_json::from_slice(&bytes)?;
                if tree["truncated"] == true {
                    bail!(
                        "GitHub returned an incomplete file tree; link directly to a smaller skill folder"
                    );
                }
                let blobs = tree["tree"]
                    .as_array()
                    .context("GitHub returned no file tree")?
                    .iter()
                    .filter(|item| item["type"] == "blob")
                    .cloned()
                    .collect::<Vec<_>>();
                if blobs.iter().any(|item| item["path"] == sub) {
                    sub = parent(&sub).into();
                }
                selected = Some((
                    reference,
                    sub,
                    tree["sha"]
                        .as_str()
                        .context("GitHub returned no immutable revision")?
                        .to_owned(),
                    blobs,
                ));
                break;
            }
            Err(error) => {
                let message = error.to_string();
                if !message.contains("HTTP 404") && !message.contains("HTTP 422") {
                    return Err(error);
                }
            }
        }
    }
    let (reference, sub, sha, blobs) =
        selected.context("No public skill repository or branch was found at this link")?;
    let skills: Vec<_> = blobs
        .iter()
        .filter_map(|item| item["path"].as_str())
        .filter(|path| {
            (sub.is_empty() || *path == sub || path.starts_with(&format!("{sub}/")))
                && file_name(path) == FILE
        })
        .map(parent)
        .map(str::to_owned)
        .collect();
    let dir = if skills.contains(&sub) {
        sub
    } else {
        choose_skill(&skills, want, &hub.repo, false)?
    };
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let others: Vec<_> = skills
        .iter()
        .filter(|skill| **skill != dir)
        .map(|skill| format!("{skill}/"))
        .collect();
    let mut files = BTreeMap::new();
    let mut total = 0;
    for item in blobs {
        let Some(path) = item["path"].as_str() else {
            continue;
        };
        if !path.starts_with(&prefix) || others.iter().any(|other| path.starts_with(other)) {
            continue;
        }
        if item["mode"] == "120000" {
            bail!("Skills containing symbolic links cannot be installed");
        }
        let name = safe_relative(&path[prefix.len()..])?;
        if name.split('/').any(|part| SKIP.contains(&part)) {
            continue;
        }
        if files.len() >= MAX_FILES || item["size"].as_u64().is_some_and(|n| n > MAX_FILE as u64) {
            bail!("Skill exceeds its file limits");
        }
        let encoded = path
            .split('/')
            .map(url_segment)
            .collect::<Vec<_>>()
            .join("/");
        let data = download(&format!(
            "https://raw.githubusercontent.com/{}/{}/{sha}/{encoded}",
            hub.owner, hub.repo
        ))?;
        total += data.len();
        if data.len() > MAX_FILE || total > MAX_BYTES {
            bail!("Skill exceeds its byte limits");
        }
        files.insert(name, data);
    }
    let folder = if dir.is_empty() {
        hub.repo.clone()
    } else {
        file_name(&dir).into()
    };
    let source = format!(
        "https://github.com/{}/{}/tree/{reference}{}",
        hub.owner,
        hub.repo,
        if dir.is_empty() {
            String::new()
        } else {
            format!("/{dir}")
        }
    );
    Ok((files, folder, source))
}
fn choose_skill(skills: &[String], want: &str, fallback: &str, shallow: bool) -> Result<String> {
    if skills.is_empty() {
        bail!("No SKILL.md was found");
    }
    let named = skills
        .iter()
        .filter(|dir| file_name(dir) == want && !want.is_empty())
        .collect::<Vec<_>>();
    if named.len() == 1 {
        return Ok(named[0].clone());
    }
    let minimum = skills
        .iter()
        .map(|path| {
            if path.is_empty() {
                0
            } else {
                path.split('/').count()
            }
        })
        .min()
        .unwrap_or(0);
    let options = skills
        .iter()
        .filter(|path| {
            !shallow
                || (if path.is_empty() {
                    0
                } else {
                    path.split('/').count()
                }) == minimum
        })
        .collect::<Vec<_>>();
    if options.len() == 1 {
        return Ok(options[0].clone());
    }
    Err(Choices {
        choices: options
            .into_iter()
            .map(|path| {
                if path.is_empty() {
                    fallback.into()
                } else {
                    file_name(path).into()
                }
            })
            .collect(),
    }
    .into())
}
pub fn select_archive(
    entries: BTreeMap<String, Vec<u8>>,
    fallback: &str,
    want: &str,
) -> Result<(BTreeMap<String, Vec<u8>>, String)> {
    let skills = entries
        .keys()
        .filter(|path| file_name(path) == FILE)
        .map(|path| parent(path).into())
        .collect::<Vec<String>>();
    let dir = choose_skill(&skills, want, fallback, true)?;
    let prefix = if dir.is_empty() {
        String::new()
    } else {
        format!("{dir}/")
    };
    let folder = if dir.is_empty() {
        fallback.into()
    } else {
        file_name(&dir).into()
    };
    let files = entries
        .into_iter()
        .filter_map(|(name, data)| {
            name.strip_prefix(&prefix)
                .filter(|name| !name.split('/').any(|part| SKIP.contains(&part)))
                .map(|name| (name.to_owned(), data))
        })
        .collect();
    Ok((files, folder))
}

/// ZIP entries are validated before any filesystem writes, including CRC and inflate bounds.
pub fn unzip(bytes: &[u8]) -> Result<BTreeMap<String, Vec<u8>>> {
    fn number(bytes: &[u8], at: usize, n: usize) -> Result<u32> {
        let slice = bytes
            .get(at..at.checked_add(n).context("ZIP offset overflow")?)
            .context("Damaged ZIP archive")?;
        Ok(slice
            .iter()
            .enumerate()
            .fold(0, |value, (i, byte)| value | (u32::from(*byte) << (i * 8))))
    }
    let end = (bytes.len().saturating_sub(65557)..bytes.len().saturating_sub(21))
        .rev()
        .find(|&at| bytes.get(at..at + 4) == Some(b"PK\x05\x06"))
        .context("This is not a ZIP archive")?;
    if number(bytes, end + 4, 2)? != 0 || number(bytes, end + 6, 2)? != 0 {
        bail!("Split ZIP archives are not supported");
    }
    let count = number(bytes, end + 10, 2)? as usize;
    if count > MAX_FILES + 100 {
        bail!("Archive contains too many entries");
    }
    let mut at = number(bytes, end + 16, 4)? as usize;
    let mut out = BTreeMap::new();
    let mut total = 0usize;
    for _ in 0..count {
        if number(bytes, at, 4)? != 0x02014b50 {
            bail!("Damaged ZIP directory");
        }
        let flags = number(bytes, at + 8, 2)?;
        let method = number(bytes, at + 10, 2)?;
        let crc = number(bytes, at + 16, 4)?;
        let packed = number(bytes, at + 20, 4)? as usize;
        let size = number(bytes, at + 24, 4)? as usize;
        let names = number(bytes, at + 28, 2)? as usize;
        let extra = number(bytes, at + 30, 2)? as usize;
        let notes = number(bytes, at + 32, 2)? as usize;
        let mode = number(bytes, at + 38, 4)? >> 16;
        let local = number(bytes, at + 42, 4)? as usize;
        let name = std::str::from_utf8(
            bytes
                .get(at + 46..at + 46 + names)
                .context("Damaged ZIP filename")?,
        )?
        .replace('\\', "/");
        at = at
            .checked_add(46 + names + extra + notes)
            .context("ZIP offset overflow")?;
        if name.ends_with('/') {
            safe_relative(name.trim_end_matches('/'))?;
            continue;
        }
        let name = safe_relative(&name)?;
        if flags & 1 != 0 || mode & 0xf000 == 0xa000 {
            bail!("Encrypted or symbolic-link archive entries are not supported");
        }
        if out.len() >= MAX_FILES || size > MAX_FILE {
            bail!("Archive exceeds its file limits");
        }
        total = total.checked_add(size).context("ZIP size overflow")?;
        if total > MAX_BYTES {
            bail!("Archive exceeds 40 MiB");
        }
        if number(bytes, local, 4)? != 0x04034b50 {
            bail!("Damaged ZIP local header");
        }
        let local_name = number(bytes, local + 26, 2)? as usize;
        let local_extra = number(bytes, local + 28, 2)? as usize;
        let start = local
            .checked_add(30 + local_name + local_extra)
            .context("ZIP offset overflow")?;
        let source = bytes
            .get(start..start.checked_add(packed).context("ZIP size overflow")?)
            .context("Damaged ZIP data")?;
        let mut data = Vec::new();
        match method {
            0 => data.extend_from_slice(source),
            8 => {
                flate2::read::DeflateDecoder::new(source)
                    .take(MAX_FILE as u64 + 1)
                    .read_to_end(&mut data)?;
            }
            _ => bail!("Unsupported ZIP compression"),
        }
        if data.len() != size || data.len() > MAX_FILE || crc32fast::hash(&data) != crc {
            bail!("ZIP contents fail their size or checksum validation");
        }
        if out.insert(name, data).is_some() {
            bail!("Archive contains duplicate paths");
        }
    }
    Ok(out)
}
