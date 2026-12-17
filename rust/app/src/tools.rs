//! Filesystem tools scoped to the conversation's selected workspace.
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Component, Path, PathBuf},
};

pub(crate) const MAX_FILE: u64 = 20 * 1024 * 1024;

pub(crate) fn physical(path: &Path) -> Result<PathBuf> {
    let mut parent = path.to_path_buf();
    let mut tail = Vec::new();
    loop {
        match fs::canonicalize(&parent) {
            Ok(mut resolved) => {
                for component in tail.iter().rev() {
                    resolved.push(component);
                }
                return Ok(resolved);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                tail.push(
                    parent
                        .file_name()
                        .context("Path has no existing ancestor")?
                        .to_owned(),
                );
                if !parent.pop() {
                    bail!("Path has no existing ancestor");
                }
            }
            Err(error) => return Err(error).context("Resolve tool path"),
        }
    }
}
pub(crate) fn lexical(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            part => clean.push(part.as_os_str()),
        }
    }
    clean
}

pub fn resolve(cwd: &Path, private_root: &Path, given: &str) -> Result<PathBuf> {
    if given.trim().is_empty() {
        bail!("path is empty");
    }
    let root = fs::canonicalize(cwd).context("This chat's project folder does not exist")?;
    if !root.is_dir() {
        bail!("The project folder is not a directory");
    }
    let raw = Path::new(given);
    let joined = if raw.is_absolute() {
        raw.to_path_buf()
    } else {
        root.join(raw)
    };
    // Normalize `..` before resolving existing parents, including new files.
    let clean = lexical(&joined);
    let path = physical(&clean)?;
    if !path.starts_with(&root) {
        bail!("That path is outside this chat's project folder");
    }
    let private = physical(private_root)?;
    if path.starts_with(&private) {
        bail!("Application data is private and cannot be opened from a folder.");
    }
    Ok(path)
}

fn argument<'a>(args: &'a Value, name: &str) -> Result<&'a str> {
    args.get(name)
        .and_then(Value::as_str)
        .with_context(|| format!("{name} must be a string"))
}

fn text_file(path: &Path) -> Result<(String, bool, bool)> {
    let metadata = fs::metadata(path)?;
    if metadata.is_dir() {
        bail!("{} is a folder, use list_files", path.display());
    }
    if metadata.len() > MAX_FILE {
        bail!("File is larger than 20 MB; read a smaller file instead");
    }
    let bytes = fs::read(path)?;
    if bytes.contains(&0) {
        bail!("{} is a binary file", path.display());
    }
    let bom = bytes.starts_with(&[0xef, 0xbb, 0xbf]);
    let text = String::from_utf8(if bom { bytes[3..].to_vec() } else { bytes })
        .context("File is not UTF-8 text")?;
    let crlf = text.contains("\r\n");
    Ok((text, bom, crlf))
}

fn newlines(text: &str, crlf: bool) -> String {
    if crlf {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}

pub fn run(
    name: &str,
    args: &Value,
    cwd: &Path,
    private_root: &Path,
    allow_write: bool,
) -> Result<Value> {
    let given = args
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or(if name == "list_files" { "." } else { "" });
    match name {
        "read_file" => {
            let path = resolve(cwd, private_root, given)?;
            let (text, _, _) = text_file(&path)?;
            let lines: Vec<_> = text
                .split('\n')
                .map(|line| line.strip_suffix('\r').unwrap_or(line))
                .collect();
            let start = args
                .get("offset")
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .max(1) as usize;
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(400)
                .clamp(1, 400) as usize;
            let selected: Vec<_> = lines.iter().skip(start - 1).take(limit).copied().collect();
            let full = selected.join("\n");
            let cut = full.chars().count() > 40_000;
            let text: String = full.chars().take(40_000).collect();
            Ok(
                json!({"path":path,"text":text,"start":start,"end":start-1+selected.len(),"total":lines.len(),"cut":cut}),
            )
        }
        "write_file" => {
            if !allow_write {
                bail!("This action needs approval before writing files");
            }
            let content = argument(args, "content")?;
            if content.len() as u64 > MAX_FILE {
                bail!("Content is larger than 20 MB");
            }
            let path = resolve(cwd, private_root, given)?;
            let existed = path.exists();
            let (_, bom, crlf) = if existed {
                text_file(&path)?
            } else {
                (String::new(), false, false)
            };
            let text = format!(
                "{}{}",
                if bom { "\u{feff}" } else { "" },
                newlines(content, crlf)
            );
            fs::create_dir_all(path.parent().context("Path has no parent")?)?;
            fs::write(&path, text)?;
            Ok(json!({"path":path,"created":!existed,"lines":content.split('\n').count()}))
        }
        "edit_file" => {
            if !allow_write {
                bail!("This action needs approval before editing files");
            }
            let before = argument(args, "old_string")?;
            let after = argument(args, "new_string")?;
            if before.is_empty() {
                bail!("old_string is empty. To create a file or replace all of it use write_file.");
            }
            if before == after {
                bail!("old_string and new_string are the same");
            }
            let path = resolve(cwd, private_root, given)?;
            let (text, bom, crlf) = text_file(&path)?;
            let find = newlines(before, crlf);
            let put = newlines(after, crlf);
            let count = text.matches(&find).count();
            if count == 0 {
                bail!(
                    "old_string was not found in {given}. Read the file again and copy the exact text, including spaces and indentation."
                );
            }
            let all = args
                .get("replace_all")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if count > 1 && !all {
                bail!(
                    "old_string appears {count} times in {given}. Include more surrounding lines so it is unique, or set replace_all to true."
                );
            }
            let next = if all {
                text.replace(&find, &put)
            } else {
                text.replacen(&find, &put, 1)
            };
            fs::write(
                &path,
                format!("{}{next}", if bom { "\u{feff}" } else { "" }),
            )?;
            Ok(json!({"path":path,"replaced":if all {count} else {1}}))
        }
        "list_files" => {
            let path = resolve(cwd, private_root, given)?;
            let depth = args
                .get("depth")
                .and_then(Value::as_u64)
                .unwrap_or(2)
                .clamp(1, 5) as usize;
            let mut lines = Vec::new();
            let mut count = 0;
            let mut more = false;
            list(
                &path,
                depth,
                0,
                &mut lines,
                &mut count,
                &mut more,
                private_root,
            )?;
            Ok(json!({"path":path,"text":lines.join("\n"),"count":count,"more":more}))
        }
        _ => bail!("Unknown or unavailable native tool {name}"),
    }
}

fn list(
    path: &Path,
    depth: usize,
    level: usize,
    lines: &mut Vec<String>,
    count: &mut usize,
    more: &mut bool,
    private_root: &Path,
) -> Result<()> {
    let mut entries = fs::read_dir(path)?.collect::<std::io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| {
        (
            !entry.file_type().is_ok_and(|kind| kind.is_dir()),
            entry.file_name(),
        )
    });
    for entry in entries {
        if *count >= 1000 {
            *more = true;
            break;
        }
        let kind = entry.file_type()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let heavy = [".git", "node_modules", "target", ".venv", "venv"]
            .contains(&name.to_lowercase().as_str());
        let indent = "  ".repeat(level);
        let tail = if kind.is_dir() {
            if heavy && level + 1 < depth {
                "/  (not expanded)"
            } else {
                "/"
            }
        } else if kind.is_symlink() {
            "  (symbolic link)"
        } else {
            ""
        };
        lines.push(format!("{indent}{name}{tail}"));
        *count += 1;
        if kind.is_dir()
            && !heavy
            && level + 1 < depth
            && !physical(&entry.path())?.starts_with(physical(private_root)?)
        {
            list(
                &entry.path(),
                depth,
                level + 1,
                lines,
                count,
                more,
                private_root,
            )?;
        }
    }
    Ok(())
}
