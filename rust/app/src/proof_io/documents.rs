use super::*;
use regex::Regex;
use std::{
    fs::{self, File},
    io::Read,
};
mod office;
pub(super) const BYTES: u64 = 30 * 1024 * 1024;
pub(super) fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("fixed proof pattern")
}
pub(super) fn prefix(text: &str, n: usize) -> String {
    crate::plan::prefix(text, n)
}
pub(super) fn tidy(text: &str) -> String {
    let text = re("[ \\t\u{a0}]+").replace_all(text, " ");
    let text = re(" *\\n *").replace_all(&text, "\n");
    re("\\n{3,}").replace_all(&text, "\n\n").trim().to_owned()
}
#[derive(Debug)]
pub(super) struct EntityError;
impl std::fmt::Display for EntityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Numeric entity is outside the Unicode code point range")
    }
}
impl std::error::Error for EntityError {}
pub(super) fn decode(text: &str) -> Result<String> {
    let mut units = Vec::new();
    let mut at = 0;
    for found in re(r"(?i)&(#x[0-9a-f]+|#\d+|\w+);").captures_iter(text) {
        let whole = found.get(0).expect("entity capture");
        units.extend(text[at..whole.start()].encode_utf16());
        let code = found[1].to_ascii_lowercase();
        if let Some(numeric) = code.strip_prefix('#') {
            let number = if let Some(hex) = numeric.strip_prefix('x') {
                u32::from_str_radix(hex, 16).ok()
            } else {
                numeric.parse::<u32>().ok()
            };
            let Some(number) = number.filter(|n| *n <= 0x10ffff) else {
                return Err(EntityError.into());
            };
            if number <= 0xffff {
                units.push(number as u16);
            } else {
                units.extend(
                    char::from_u32(number)
                        .expect("checked code point")
                        .encode_utf16(&mut [0; 2])
                        .iter()
                        .copied(),
                );
            }
        } else {
            units.extend(
                match code.as_str() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "quot" => "\"",
                    "apos" => "'",
                    "nbsp" => " ",
                    _ => whole.as_str(),
                }
                .encode_utf16(),
            );
        }
        at = whole.end();
    }
    units.extend(text[at..].encode_utf16());
    // Preserve representable pairs, including pairs split across numeric entities.
    // Rust strings cannot retain Source's isolated half-surrogate (documented).
    Ok(char::decode_utf16(units)
        .filter_map(std::result::Result::ok)
        .collect())
}
pub(super) fn read(host: &Host<'_>, path: &Path, limit: u64) -> Result<Vec<u8>> {
    host.check()?;
    let path = host.checked(path)?;
    let stat = fs::metadata(&path)?;
    ensure!(stat.is_file(), "Proof input is not a regular file");
    ensure!(stat.len() <= limit, "Proof input exceeds its bounded limit");
    let mut file = File::open(path)?;
    let mut out = Vec::new();
    let mut chunk = [0; 16384];
    loop {
        host.check()?;
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        ensure!(
            out.len() as u64 + n as u64 <= limit,
            "Proof input exceeds its bounded limit"
        );
        host.budget(n)?;
        out.extend_from_slice(&chunk[..n]);
    }
    Ok(out)
}
fn headings(file: &str, text: &str) -> Result<Vec<String>> {
    if re(r"(?i)\.(md|markdown)$").is_match(file) {
        return Ok(re(r"(?m)^#{1,3}\s+(.+?)\s*#*\s*$")
            .captures_iter(text)
            .map(|m| m[1].trim().to_owned())
            .collect());
    }
    if re(r"(?i)\.html?$").is_match(file) {
        let headings = re(r"(?is)<h[1-3][^>]*>(.*?)</h[1-3]>")
            .captures_iter(text)
            .map(|m| -> Result<String> {
                Ok(re(r"\s+")
                    .replace_all(&decode(&re(r"<[^>]+>").replace_all(&m[1], ""))?, " ")
                    .trim()
                    .to_owned())
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(headings.into_iter().filter(|s| !s.is_empty()).collect());
    }
    Ok(vec![])
}
fn text_document(file: &str, ext: &str, raw: &[u8]) -> Result<Value> {
    let text = String::from_utf8_lossy(raw);
    let shown = if matches!(ext, "html" | "htm") {
        let text = re(r"(?is)<script[\s\S]*?</script>").replace_all(&text, " ");
        let text = re(r"(?is)<style[\s\S]*?</style>").replace_all(&text, " ");
        decode(&re(r"<[^>]+>").replace_all(&text, " "))?
    } else {
        text.to_string()
    };
    Ok(
        json!({"kind":if ext=="csv"{"table"}else{"text"},"text":shown,"headings":headings(file,&text)?,"rows":if ext=="csv"{text.split('\n').filter(|s|!s.trim().is_empty()).count()}else{0}}),
    )
}
pub(super) async fn facts(host: &Host<'_>, given: &Value) -> Result<Value> {
    let Some(file) = given.as_str().filter(|s| Path::new(s).is_absolute()) else {
        return Ok(json!({"exists":false}));
    };
    let path = host.checked(Path::new(file))?;
    let stat = match fs::metadata(&path) {
        Ok(stat) => stat,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"exists":false})),
        Err(e) => return Err(e.into()),
    };
    if stat.is_dir() {
        let mut count = 0;
        for entry in fs::read_dir(&path)? {
            host.check()?;
            entry?;
            count += 1;
            ensure!(count <= 100_000, "Proof folder exceeds entry limit");
        }
        return Ok(json!({"exists":true,"folder":true,"entries":count}));
    }
    ensure!(stat.is_file(), "Proof input is not a regular file");
    let mut out = json!({"exists":true,"size":stat.len()});
    if stat.len() > BYTES {
        return Ok(out);
    }
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let found = if ext == "pdf" {
        match super::pdf::study(host, &path).await {
            Ok(found) => Some(found),
            Err(error) if error.is::<ReadLimit>() => return Err(error),
            Err(_) => {
                host.check()?;
                None
            }
        }
    } else {
        let raw = read(host, &path, BYTES)?;
        let parsed = if matches!(
            ext.as_str(),
            "docx" | "docm" | "pptx" | "pptm" | "xlsx" | "xlsm"
        ) {
            office::document(host, &raw, &ext)
        } else {
            if raw.iter().take(8000).any(|b| *b == 0) {
                out["binary"] = json!(true);
                return Ok(out);
            }
            text_document(file, &ext, &raw).map(Some)
        };
        match parsed {
            Err(error) if error.is::<EntityError>() => None,
            other => other?,
        }
    };
    let Some(found) = found else {
        out["unreadable"] = json!(true);
        return Ok(out);
    };
    let text = tidy(found["text"].as_str().unwrap_or(""));
    out["kind"] = found["kind"].clone();
    out["words"] = json!(
        re(r"[\p{L}\p{N}]+(?:['’-][\p{L}\p{N}]+)*")
            .find_iter(&text)
            .count()
    );
    out["headings"] = json!(
        found["headings"]
            .as_array()
            .map(|h| h.iter().take(12).cloned().collect::<Vec<_>>())
            .unwrap_or_default()
    );
    for key in ["pages", "slides", "rows"] {
        out[key] = found.get(key).cloned().unwrap_or(json!(0));
    }
    out["sheets"] = found.get("sheets").cloned().unwrap_or(Value::Null);
    out["excerpt"] = json!(prefix(&text, 1200));
    out["text"] = json!(prefix(&text, 12000));
    host.check()?;
    Ok(out)
}
pub(super) fn project(host: &Host<'_>) -> Result<Value> {
    let has = |name: &str| -> bool {
        host.checked(&host.workspace.join(name))
            .is_ok_and(|p| p.exists())
    };
    let read_text = |name: &str| -> Result<String> {
        let path = host.workspace.join(name);
        if !has(name) {
            return Ok(String::new());
        }
        Ok(String::from_utf8_lossy(&read(host, &path, BYTES)?).into_owned())
    };
    let mut checks = vec![];
    let pkg = read_text("package.json")?;
    if !pkg.is_empty() {
        let parsed: Value = serde_json::from_str(&pkg).unwrap_or(Value::Null);
        let scripts = &parsed["scripts"];
        let runner = if has("pnpm-lock.yaml") {
            "pnpm"
        } else if has("yarn.lock") {
            "yarn"
        } else if has("bun.lockb") || has("bun.lock") {
            "bun"
        } else {
            "npm"
        };
        if crate::js_value::truthy(&scripts["test"])
            && !re("(?i)no test specified").is_match(&crate::js_value::string(&scripts["test"]))
        {
            checks.push(format!("{runner} test"));
        }
        for name in ["build", "typecheck", "lint", "check"] {
            if crate::js_value::truthy(&scripts[name]) {
                checks.push(format!("{runner} run {name}"));
            }
        }
    }
    let python = format!(
        "{}\n{}\n{}",
        read_text("pyproject.toml")?,
        read_text("setup.cfg")?,
        read_text("tox.ini")?
    );
    if has("pytest.ini") || re(r"\[tool\.pytest|\[pytest\]|\[tool:pytest\]").is_match(&python) {
        checks.push("python -m pytest".into());
    }
    for (file, check) in [("Cargo.toml", "cargo test"), ("go.mod", "go test ./...")] {
        if has(file) {
            checks.push(check.into());
        }
    }
    if re("(?m)^test:").is_match(&read_text("Makefile")?) {
        checks.push("make test".into());
    }
    let mut seen = 0;
    let tests = walk(host, Path::new(""), 0, &mut seen)?;
    Ok(json!({"checks":checks,"tests":tests}))
}
fn walk(host: &Host<'_>, rel: &Path, depth: usize, seen: &mut usize) -> Result<bool> {
    if depth > 4 || *seen > 3000 {
        return Ok(false);
    }
    let path = host.checked(&host.workspace.join(rel))?;
    let Ok(entries) = fs::read_dir(path) else {
        return Ok(false);
    };
    for entry in entries {
        host.check()?;
        *seen += 1;
        if *seen > 3000 {
            return Ok(false);
        }
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let child = rel.join(name.as_ref());
        // Never descend into private/escaped physical aliases, even when the project is Home.
        if host.checked(&host.workspace.join(&child)).is_err() {
            continue;
        }
        if entry.file_type()?.is_dir() {
            if !name.starts_with('.')
                && !["node_modules", "dist", "build", "out", "target", "vendor", "venv", "__pycache__", "coverage"].contains(&name.as_ref())
                && walk(host, &child, depth + 1, seen)? {
                return Ok(true);
            }
        } else if re(r"(?i)(^|[/\\])(tests?|__tests__|specs?)[/\\]|[.-](test|spec)\.\w+$|_test\.(go|py)$|(^|[/\\])test_[\w-]+\.py$").is_match(&child.to_string_lossy()) {
            return Ok(true);
        }
    }
    Ok(false)
}
