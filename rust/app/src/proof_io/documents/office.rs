//! Source desktop/proof.js Office readers, without archive extraction to disk.
use super::*;
use std::collections::BTreeMap;
const PART: usize = 20 * 1024 * 1024;
struct Zip<'a> {
    data: &'a [u8],
    parts: BTreeMap<String, (u16, usize, usize, usize)>,
    names: Vec<String>,
}
fn u16at(b: &[u8], n: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(n..n + 2)?.try_into().ok()?))
}
fn u32at(b: &[u8], n: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(n..n + 4)?.try_into().ok()?))
}
impl<'a> Zip<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let end = (data.len().saturating_sub(65557)..=data.len().checked_sub(22)?)
            .rev()
            .find(|at| u32at(data, *at) == Some(0x06054b50))?;
        let count = u16at(data, end + 10)?;
        let mut at = u32at(data, end + 16)? as usize;
        let mut parts = BTreeMap::new();
        let mut names = vec![];
        for _ in 0..count {
            if u32at(data, at) != Some(0x02014b50) {
                break;
            }
            let (method, size, full, local) = (
                u16at(data, at + 10)?,
                u32at(data, at + 20)? as usize,
                u32at(data, at + 24)? as usize,
                u32at(data, at + 42)? as usize,
            );
            let (name_len, extra, note) = (
                u16at(data, at + 28)? as usize,
                u16at(data, at + 30)? as usize,
                u16at(data, at + 32)? as usize,
            );
            let name = String::from_utf8_lossy(data.get(at + 46..at + 46 + name_len)?).into_owned();
            if !parts.contains_key(&name) {
                names.push(name.clone());
            }
            parts.insert(name, (method, size, full, local));
            at = at.checked_add(46 + name_len + extra + note)?;
        }
        Some(Self { data, parts, names })
    }
    fn read(&self, host: &Host<'_>, name: &str) -> Result<Option<String>> {
        host.check()?;
        let Some(&(method, size, full, local)) = self.parts.get(name) else {
            return Ok(None);
        };
        if full > PART || u32at(self.data, local) != Some(0x04034b50) {
            return Ok(None);
        }
        let Some((name_len, extra)) =
            u16at(self.data, local + 26).zip(u16at(self.data, local + 28))
        else {
            return Ok(None);
        };
        let Some(start) = local.checked_add(30 + name_len as usize + extra as usize) else {
            return Ok(None);
        };
        let Some(end) = start.checked_add(size) else {
            return Ok(None);
        };
        let Some(bytes) = self.data.get(start..end) else {
            return Ok(None);
        };
        let bytes = match method {
            0 => {
                if bytes.len() > PART {
                    return Ok(None);
                }
                bytes.to_vec()
            }
            8 => {
                let mut decoder = flate2::read::DeflateDecoder::new(bytes);
                let mut out = vec![];
                let mut chunk = [0; 16384];
                loop {
                    host.check()?;
                    let n = match decoder.read(&mut chunk) {
                        Ok(n) => n,
                        Err(_) => return Ok(None),
                    };
                    if n == 0 {
                        break;
                    }
                    if out.len() + n > PART {
                        return Ok(None);
                    }
                    out.extend_from_slice(&chunk[..n]);
                }
                out
            }
            _ => return Ok(None),
        };
        host.budget(bytes.len())?;
        Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
    }
}
fn raw_content(text: &str, pattern: &str) -> Vec<String> {
    re(pattern)
        .find_iter(text)
        .map(|m| re("<[^>]+>").replace_all(m.as_str(), "").into_owned())
        .collect()
}
fn content(text: &str, pattern: &str) -> Result<Vec<String>> {
    raw_content(text, pattern)
        .iter()
        .map(|s| decode(s))
        .collect()
}
pub(super) fn document(host: &Host<'_>, data: &[u8], ext: &str) -> Result<Option<Value>> {
    let Some(zip) = Zip::new(data) else {
        return Ok(None);
    };
    if matches!(ext, "docx" | "docm") {
        let Some(xml) = zip
            .read(host, "word/document.xml")?
            .filter(|s| !s.is_empty())
        else {
            return Ok(None);
        };
        let mut lines = vec![];
        let mut headings = vec![];
        for paragraph in re(r"(?s)<w:p[ >].*?</w:p>").find_iter(&xml) {
            host.check()?;
            let line =
                decode(&raw_content(paragraph.as_str(), r"<w:t(?: [^>]*)?>[^<]*</w:t>").join(""))?
                    .trim()
                    .to_owned();
            if line.is_empty() {
                continue;
            }
            if re(r#"<w:pStyle w:val="(Title|Heading\d|\w*[Hh]eading\w*|Заголовок\d*)""#)
                .is_match(paragraph.as_str())
            {
                headings.push(line.clone());
            }
            lines.push(line);
        }
        let app = zip.read(host, "docProps/app.xml")?.unwrap_or_default();
        let pages = re(r"<Pages>(\d+)</Pages>")
            .captures(&app)
            .and_then(|m| m[1].parse::<u64>().ok())
            .unwrap_or(0);
        return Ok(Some(
            json!({"kind":"Word document","text":lines.join("\n"),"headings":headings,"pages":pages}),
        ));
    }
    if matches!(ext, "pptx" | "pptm") {
        let mut slides = zip
            .names
            .iter()
            .filter(|s| re(r"^ppt/slides/slide\d+\.xml$").is_match(s))
            .collect::<Vec<_>>();
        slides.sort_by_key(|s| s[16..].trim_end_matches(".xml").parse::<u64>().unwrap_or(0));
        let mut lines = vec![];
        let mut headings = vec![];
        for slide in &slides {
            let xml = zip.read(host, slide)?.unwrap_or_default();
            let words = content(&xml, r"<a:t>[^<]*</a:t>")?
                .into_iter()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>();
            if let Some(first) = words.first() {
                headings.push(first.clone());
            }
            lines.push(words.join(" "));
        }
        return Ok(Some(
            json!({"kind":"slide deck","text":lines.join("\n"),"headings":headings,"slides":slides.len()}),
        ));
    }
    let Some(book) = zip.read(host, "xl/workbook.xml")?.filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let mut sheets = vec![];
    for (k, m) in re(r#"<sheet [^>]*name="([^"]*)""#)
        .captures_iter(&book)
        .enumerate()
    {
        let xml = zip
            .read(host, &format!("xl/worksheets/sheet{}.xml", k + 1))?
            .unwrap_or_default();
        sheets.push(json!({"name":decode(&m[1])?,"rows":re(r"<row[ >]").find_iter(&xml).count()}));
    }
    let strings = zip.read(host, "xl/sharedStrings.xml")?.unwrap_or_default();
    Ok(Some(
        json!({"kind":"spreadsheet","text":content(&strings,r"<t(?: [^>]*)?>[^<]*</t>")?.join("\n"),"headings":[],"sheets":sheets}),
    ))
}
