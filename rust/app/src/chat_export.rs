//! Source-compatible conversation documents; generating or saving an export never mutates a chat.
use crate::localization::{js_string, js_truthy as truthy};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Markdown,
    Html,
    Pdf,
}
impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Html => "html",
            Self::Pdf => "pdf",
        }
    }
}
pub struct Labels {
    pub you: String,
    pub scoria: String,
    pub compacted: String,
}
pub fn filename(name: &str, format: Format) -> String {
    let mut stem = String::new();
    let mut replaced = false;
    for c in (if name.is_empty() { "chat" } else { name }).chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
            stem.push(c);
            replaced = false;
        } else if !replaced {
            stem.push('-');
            replaced = true;
        }
    }
    stem.truncate(stem.len().min(60));
    format!(
        "{}.{}",
        if stem.is_empty() { "chat" } else { &stem },
        format.extension()
    )
}

pub fn transcript(messages: &[Value], title: &str, labels: &Labels) -> Result<String> {
    let mut lines = if title.is_empty() {
        Vec::new()
    } else {
        vec![format!("# {title}"), String::new()]
    };
    for message in messages {
        if message.is_null() {
            bail!("Transcript message is null");
        }
        match message["role"].as_str() {
            Some("user") => {
                let words = if truthy(&message["text"]) {
                    js_string(&message["text"])
                } else {
                    message["content"].as_str().unwrap_or("").into()
                };
                lines.extend([
                    format!("## {}", labels.you),
                    String::new(),
                    words,
                    String::new(),
                ]);
            }
            Some("assistant") => {
                let mut parts = Vec::new();
                let has_steps = match &message["steps"] {
                    Value::Array(steps) => !steps.is_empty(),
                    Value::String(steps) => !steps.is_empty(),
                    Value::Object(steps) if steps.get("length").is_some_and(truthy) => {
                        bail!("Transcript steps are not iterable")
                    }
                    _ => false,
                };
                if has_steps {
                    for step in message["steps"].as_array().into_iter().flatten() {
                        if step.is_null() {
                            bail!("Transcript step is null");
                        }
                        if step["role"] == "assistant" && truthy(&step["content"]) {
                            parts.push(js_string(&step["content"]));
                        }
                        if let Some(calls) = step["tool_calls"].as_array() {
                            for call in calls {
                                let function = call
                                    .get("function")
                                    .filter(|function| !function.is_null())
                                    .context("Transcript tool call has no function")?;
                                parts.push(format!(
                                    "_→ {}_",
                                    function
                                        .get("name")
                                        .map(js_string)
                                        .unwrap_or_else(|| "undefined".into())
                                ));
                            }
                        } else if truthy(&step["tool_calls"])
                            && step["tool_calls"].as_str() != Some("")
                        {
                            bail!("Transcript tool calls are not iterable");
                        }
                    }
                } else if truthy(&message["content"]) {
                    parts.push(js_string(&message["content"]));
                }
                lines.extend([format!("## {}", labels.scoria), String::new()]);
                lines.extend(parts);
                lines.push(String::new());
            }
            Some("compact") => lines.extend([format!("_{}_", labels.compacted), String::new()]),
            _ => {}
        }
    }
    Ok(lines.join("\n"))
}

/// The native agent stores completed model/tool steps as a flat ledger. Recreate the original
/// assistant-part boundary for documents, without rewriting that durable ledger or provider blocks.
pub fn native_messages(messages: &[Value]) -> Vec<Value> {
    let mut output = Vec::new();
    let mut steps = Vec::new();
    let flush = |steps: &mut Vec<Value>, output: &mut Vec<Value>| {
        if !steps.is_empty() {
            output.push(json!({"role":"assistant","steps":std::mem::take(steps)}));
        }
    };
    for message in messages {
        match message["role"].as_str() {
            Some("assistant") if message["steps"].as_array().is_none_or(Vec::is_empty) => {
                steps.push(message.clone())
            }
            Some("tool") if !steps.is_empty() => steps.push(message.clone()),
            _ => {
                flush(&mut steps, &mut output);
                output.push(message.clone());
            }
        }
    }
    flush(&mut steps, &mut output);
    output
}

pub fn message_part(messages: &[Value], at: usize) -> Result<Vec<Value>> {
    let message = messages.get(at).context("Message is no longer available")?;
    if message["role"] != "assistant"
        || message["steps"]
            .as_array()
            .is_some_and(|steps| !steps.is_empty())
    {
        return Ok(vec![message.clone()]);
    }
    let part = |message: &Value| {
        matches!(message["role"].as_str(), Some("assistant" | "tool"))
            && message["steps"].as_array().is_none_or(Vec::is_empty)
    };
    let mut from = at;
    let mut until = at + 1;
    while from > 0 && part(&messages[from - 1]) {
        from -= 1;
    }
    while until < messages.len() && part(&messages[until]) {
        until += 1;
    }
    Ok(native_messages(&messages[from..until]))
}

pub fn html(markdown: &str) -> String {
    let body = markdown
        .split('\n')
        .map(|line| {
            if let Some(text) = line.strip_prefix("## ") {
                format!("<h2>{}</h2>", escape(text))
            } else if let Some(text) = line.strip_prefix("# ") {
                format!("<h1>{}</h1>", escape(text))
            } else if !line.trim_matches(js_space).is_empty() {
                format!("<p>{}</p>", escape(line))
            } else {
                String::new()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>body{{font:16px/1.6 system-ui,sans-serif;max-width:760px;margin:40px auto;padding:0 20px;color:#111}}h2{{margin-top:1.6em}}</style></head><body>\n{body}\n</body></html>"
    )
}

pub fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    save_with(path, |file| file.write_all(bytes).map_err(Into::into))
}
pub fn document_bytes(format: Format, markdown: &str) -> Result<Vec<u8>> {
    match format {
        Format::Markdown => Ok(markdown.as_bytes().to_vec()),
        Format::Html => Ok(html(markdown).into_bytes()),
        Format::Pdf => {
            let profile = PrivateProfile::new()?;
            let browser = crate::browser::Browser::launch(crate::browser::BrowserOptions {
                profile_dir: profile.path().join("chrome"),
                software_rendering: true,
                ..crate::browser::BrowserOptions::default()
            })?;
            let tab = browser.create_tab("static-pdf-export", "about:blank")?;
            let pdf = browser.print_html_pdf(&tab.id, &html(markdown))?;
            browser.shutdown()?;
            Ok(pdf)
        }
    }
}
fn save_with(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .context("Export path has no parent directory")?;
    let permissions = match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.file_type().is_file() {
                bail!("Export destination is not a regular file");
            }
            if metadata.permissions().readonly() {
                bail!("Export destination is read-only");
            }
            Some(metadata.permissions())
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).context("Cannot inspect export destination"),
    };
    let temporary = parent.join(format!(".scoria-export-{}.tmp", uuid::Uuid::new_v4()));
    let mut cleanup = TemporaryFile(Some(temporary.clone()));
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(&temporary)
        .context("Cannot create export file")?;
    write(&mut file)?;
    file.sync_all().context("Cannot flush export file")?;
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)
            .context("Cannot preserve export permissions")?;
    }
    drop(file);
    fs::rename(&temporary, path).context("Cannot save export file")?;
    cleanup.0 = None;
    Ok(())
}
struct TemporaryFile(Option<PathBuf>);
impl Drop for TemporaryFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

pub struct PrivateProfile(PathBuf);
impl PrivateProfile {
    pub fn new() -> Result<Self> {
        let path = std::env::temp_dir().join(format!("scoria-export-{}", uuid::Uuid::new_v4()));
        let mut options = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            options.mode(0o700);
        }
        options
            .create(&path)
            .context("Cannot create private PDF profile")?;
        Ok(Self(path))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}
impl Drop for PrivateProfile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn js_space(c: char) -> bool {
    matches!(c, '\u{9}'..='\u{d}' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}' | '\u{2028}' | '\u{2029}' | '\u{202f}' | '\u{205f}' | '\u{3000}' | '\u{feff}')
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_partial_write_preserves_existing_output_and_removes_temporary_clear_data() {
        let directory = PrivateProfile::new().unwrap();
        let path = directory.path().join("selected.md");
        fs::write(&path, b"existing contents").unwrap();
        let result = save_with(&path, |file| {
            file.write_all(b"partial private transcript")?;
            bail!("injected write failure")
        });
        assert!(result.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"existing contents");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }
}
