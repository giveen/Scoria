//! Safe migration from legacy `~/OpenGhost` folders, Electron Chromium `localStorage`,
//! and `safeStorage` `store/auth/keys.bin` into the native GPUI profile.
use crate::{model::Library, store::Store};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub const PROVIDERS: &[&str] = &[
    "openai",
    "anthropic",
    "deepseek",
    "openrouter",
    "opencode-go",
    "opencode",
    "copilot",
    "antigravity",
    "basalt",
    "local",
    "custom",
];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationSummary {
    pub moved_dirs: usize,
    pub moved_files: usize,
    pub skipped_existing: usize,
}

fn move_non_clobbering_file(src: &Path, dst: &Path) -> Result<bool> {
    if !src.exists() || dst.exists() {
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(src, dst).is_err() {
        fs::copy(src, dst)?;
        let _ = fs::remove_file(src);
    }
    Ok(true)
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let s = entry.path();
        let d = dst.join(entry.file_name());
        if s.is_dir() {
            copy_dir_recursive(&s, &d)?;
        } else {
            fs::copy(&s, &d)?;
        }
    }
    Ok(())
}

/// Port of `desktop/migrate-dir.js`: moves `~/OpenGhost/Chats`, `rules.json`, and `rules.log`
/// into `~/Scoria` without overwriting existing destination entries.
pub fn migrate_openghost_home(home: &Path) -> Result<MigrationSummary> {
    let mut summary = MigrationSummary::default();
    let old_root = home.join("OpenGhost");
    let new_root = home.join("Scoria");
    if !old_root.exists() {
        return Ok(summary);
    }
    let old_chats = old_root.join("Chats");
    let new_chats = new_root.join("Chats");
    if old_chats.is_dir() {
        fs::create_dir_all(&new_chats)?;
        for entry in fs::read_dir(&old_chats)? {
            let entry = entry?;
            let src = entry.path();
            let dst = new_chats.join(entry.file_name());
            if dst.exists() {
                summary.skipped_existing += 1;
                continue;
            }
            if fs::rename(&src, &dst).is_err() {
                if src.is_dir() {
                    copy_dir_recursive(&src, &dst)?;
                    let _ = fs::remove_dir_all(&src);
                } else {
                    fs::copy(&src, &dst)?;
                    let _ = fs::remove_file(&src);
                }
            }
            if dst.is_dir() {
                summary.moved_dirs += 1;
            } else {
                summary.moved_files += 1;
            }
        }
    }
    for name in ["rules.json", "rules.log"] {
        let src = old_root.join(name);
        let dst = new_root.join(name);
        if src.exists() {
            if dst.exists() {
                summary.skipped_existing += 1;
            } else if move_non_clobbering_file(&src, &dst)? {
                summary.moved_files += 1;
            }
        }
    }
    Ok(summary)
}

/// Rewrite legacy `~/OpenGhost/Chats/...` project paths in `store/index.json` to `~/Scoria/Chats/...`.
pub fn rewrite_library_index_paths(store: &Store, home: &Path) -> Result<usize> {
    let mut lib = Library::load(store)?;
    let old_prefix = home
        .join("OpenGhost")
        .join("Chats")
        .to_string_lossy()
        .into_owned();
    let new_prefix = home
        .join("Scoria")
        .join("Chats")
        .to_string_lossy()
        .into_owned();
    let mut changed = 0usize;
    for chat in &mut lib.chats {
        if let Some(rest) = chat.folder.strip_prefix(&old_prefix)
            && (rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\'))
        {
            chat.folder = format!("{new_prefix}{rest}");
            changed += 1;
        }
    }
    for folder in &mut lib.folders {
        match folder {
            Value::String(path) => {
                if let Some(rest) = path.strip_prefix(&old_prefix)
                    && (rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\'))
                {
                    *path = format!("{new_prefix}{rest}");
                    changed += 1;
                }
            }
            Value::Object(obj) => {
                if let Some(Value::String(path)) = obj.get_mut("path")
                    && let Some(rest) = path.strip_prefix(&old_prefix)
                    && (rest.is_empty() || rest.starts_with('/') || rest.starts_with('\\'))
                {
                    *path = format!("{new_prefix}{rest}");
                    changed += 1;
                }
            }
            _ => {}
        }
    }
    if changed > 0 {
        lib.save(store)?;
    }
    Ok(changed)
}

/// Read Electron `localStorage` from either an explicit `local-storage.json` export
/// or a non-locking read-only scan of `Local Storage/leveldb/*.log` WriteBatch records.
pub fn read_chromium_local_storage(profile_dir: &Path) -> Result<BTreeMap<String, String>> {
    let json_export = profile_dir.join("local-storage.json");
    if json_export.is_file() {
        let raw = fs::read_to_string(&json_export)?;
        let parsed: BTreeMap<String, Value> = serde_json::from_str(&raw)?;
        return Ok(parsed
            .into_iter()
            .map(|(k, v)| {
                let s = v
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string());
                (k, s)
            })
            .collect());
    }

    let leveldb_dir = profile_dir.join("Local Storage").join("leveldb");
    if !leveldb_dir.is_dir() {
        return Ok(BTreeMap::new());
    }
    let mut log_files: Vec<PathBuf> = fs::read_dir(&leveldb_dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("log"))
        .collect();
    log_files.sort();

    let mut applied: BTreeMap<String, (u64, Option<String>)> = BTreeMap::new();
    for path in log_files {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        for record in parse_leveldb_log_records(&bytes) {
            parse_write_batch(&record, &mut applied);
        }
    }
    Ok(applied
        .into_iter()
        .filter_map(|(k, (_, v))| v.map(|val| (k, val)))
        .collect())
}

fn parse_leveldb_log_records(bytes: &[u8]) -> Vec<Vec<u8>> {
    const BLOCK_SIZE: usize = 32_768;
    const HEADER_SIZE: usize = 7;
    let mut records = Vec::new();
    let mut current = Vec::new();
    let mut offset = 0usize;
    while offset < bytes.len() {
        let block_end = (offset + BLOCK_SIZE).min(bytes.len());
        let mut pos = offset;
        while pos + HEADER_SIZE <= block_end {
            let len = u16::from_le_bytes([bytes[pos + 4], bytes[pos + 5]]) as usize;
            let kind = bytes[pos + 6];
            pos += HEADER_SIZE;
            if len == 0 && kind == 0 {
                break;
            }
            if pos + len > block_end {
                break;
            }
            let chunk = &bytes[pos..pos + len];
            pos += len;
            match kind {
                1 => records.push(chunk.to_vec()), // Full
                2 => {
                    current.clear();
                    current.extend_from_slice(chunk);
                }
                3 => current.extend_from_slice(chunk), // Middle
                4 => {
                    current.extend_from_slice(chunk);
                    records.push(std::mem::take(&mut current));
                }
                _ => break,
            }
        }
        offset += BLOCK_SIZE;
    }
    records
}

fn read_varint32(data: &[u8], pos: &mut usize) -> Option<usize> {
    let mut result = 0usize;
    let mut shift = 0u32;
    while *pos < data.len() && shift < 35 {
        let b = data[*pos];
        *pos += 1;
        result |= usize::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
    }
    None
}

fn read_slice<'a>(data: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = read_varint32(data, pos)?;
    if *pos + len > data.len() {
        return None;
    }
    let slice = &data[*pos..*pos + len];
    *pos += len;
    Some(slice)
}

fn decode_chromium_ls_key(raw: &[u8]) -> Option<String> {
    // Chromium stores keys as `_<origin>\x00\x01<utf8-or-utf16-key>` or `_<origin>\x00\x00<utf16>`
    let sep = raw.windows(2).position(|w| w == [0x00, 0x01])?;
    if !raw.starts_with(b"_") {
        return None;
    }
    let key_bytes = &raw[sep + 2..];
    String::from_utf8(key_bytes.to_vec()).ok()
}

fn decode_chromium_ls_value(raw: &[u8]) -> Option<String> {
    let (&tag, rest) = raw.split_first()?;
    match tag {
        0x01 => String::from_utf8(rest.to_vec()).ok(),
        0x00 => {
            if !rest.len().is_multiple_of(2) {
                return None;
            }
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16(&units).ok()
        }
        _ => String::from_utf8(raw.to_vec()).ok(),
    }
}

fn parse_write_batch(batch: &[u8], out: &mut BTreeMap<String, (u64, Option<String>)>) {
    if batch.len() < 12 {
        return;
    }
    let base_seq = u64::from_le_bytes(batch[0..8].try_into().unwrap());
    let count = u32::from_le_bytes(batch[8..12].try_into().unwrap());
    let mut pos = 12usize;
    for seq in (base_seq..).take(count as usize) {
        if pos >= batch.len() {
            break;
        }
        let tag = batch[pos];
        pos += 1;
        match tag {
            1 => {
                // Put
                let Some(k_raw) = read_slice(batch, &mut pos) else {
                    break;
                };
                let Some(v_raw) = read_slice(batch, &mut pos) else {
                    break;
                };
                if let Some(k) = decode_chromium_ls_key(k_raw)
                    && let Some(v) = decode_chromium_ls_value(v_raw)
                {
                    let newer = out.get(&k).is_none_or(|(prev, _)| seq >= *prev);
                    if newer {
                        out.insert(k, (seq, Some(v)));
                    }
                }
            }
            0 => {
                // Delete
                let Some(k_raw) = read_slice(batch, &mut pos) else {
                    break;
                };
                if let Some(k) = decode_chromium_ls_key(k_raw) {
                    let newer = out.get(&k).is_none_or(|(prev, _)| seq >= *prev);
                    if newer {
                        out.insert(k, (seq, None));
                    }
                }
            }
            _ => break,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportedPreferences {
    pub language: Option<String>,
    pub theme: Option<String>,
    pub look: Option<String>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub width: Option<String>,
    pub transparency: Option<bool>,
    pub notes_layout: Option<String>,
    pub memory_on: Option<bool>,
    pub backdrops: BTreeMap<String, String>,
    pub extra: BTreeMap<String, Value>,
}

pub fn extract_preferences(ls: &BTreeMap<String, String>) -> ImportedPreferences {
    let mut out = ImportedPreferences::default();
    if let Some(v) = ls.get("openghost.lang") {
        out.language = Some(v.clone());
    }
    if let Some(v) = ls.get("openghost.theme") {
        out.theme = Some(v.clone());
    }
    if let Some(v) = ls.get("openghost.look") {
        out.look = Some(v.clone());
    }
    if let Some(v) = ls.get("openghost.mode") {
        out.mode = Some(v.clone());
    }
    if let Some(v) = ls.get("openghost.model") {
        out.model = Some(v.clone());
    }
    if let Some(v) = ls
        .get("openghost.effort")
        .or_else(|| ls.get("deepseek.effort"))
    {
        out.effort = Some(v.clone());
    }
    if let Some(v) = ls.get("openghost.width") {
        out.width = Some(v.clone());
    }
    if let Some(v) = ls.get("openghost.transparency") {
        out.transparency = Some(v != "false" && v != "0");
    }
    if let Some(v) = ls.get("openghost.notesLayout") {
        out.notes_layout = Some(v.clone());
    }
    if let Some(v) = ls.get("openghost.memory.on") {
        out.memory_on = Some(v != "false" && v != "0");
    }
    for theme in ["basalt", "dark", "light"] {
        if let Some(pick) = ls.get(&format!("openghost.backdrop.{theme}")) {
            out.backdrops.insert(theme.into(), pick.clone());
        }
    }
    for (k, v) in ls {
        if k.starts_with("openghost.") || k.starts_with("deepseek.") {
            out.extra.insert(k.clone(), json!(v));
        }
    }
    out
}

/// Apply imported Electron preferences idempotently into `native-preferences.json`.
pub fn apply_preferences_if_unmigrated(
    store: &Store,
    imported: &ImportedPreferences,
    backdrops_dir: Option<&Path>,
) -> Result<bool> {
    let existing = store
        .read("native-preferences")?
        .unwrap_or_else(|| json!({}));
    if existing
        .get("migratedFromElectron")
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Ok(false);
    }
    let mut map = existing.as_object().cloned().unwrap_or_else(Map::new);
    let mut set_if_absent = |key: &str, val: Value| {
        if !map.contains_key(key) {
            map.insert(key.into(), val);
        }
    };
    if let Some(v) = &imported.language {
        set_if_absent("language", json!(v));
    }
    if let Some(v) = &imported.theme {
        set_if_absent("theme", json!(v));
    }
    if let Some(v) = &imported.mode {
        set_if_absent("mode", json!(v));
    }
    if let Some(v) = &imported.model {
        set_if_absent("model", json!(v));
    }
    if let Some(v) = &imported.effort {
        set_if_absent("effort", json!(v));
    }
    if let Some(v) = &imported.width {
        set_if_absent("width", json!(v));
    }
    if let Some(v) = imported.transparency {
        set_if_absent("transparency", json!(v));
    }
    if let Some(v) = &imported.notes_layout {
        set_if_absent("notesLayout", json!(v));
    }
    if let Some(v) = &imported.look {
        set_if_absent("look", json!(v));
    }
    map.insert("migratedFromElectron".into(), json!(true));
    store.write("native-preferences", &Value::Object(map))?;

    if !imported.backdrops.is_empty()
        && let Some(dir) = backdrops_dir
    {
        let picks_path = dir.join("picks.json");
        if !picks_path.exists() {
            fs::create_dir_all(dir)?;
            fs::write(
                picks_path,
                serde_json::to_string_pretty(&imported.backdrops)?,
            )?;
        }
    }
    Ok(true)
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyMigrationReport {
    pub imported_providers: Vec<String>,
    pub was_plaintext: bool,
    pub unsupported_platform_ciphertext: bool,
}

/// Import Electron `store/auth/keys.bin` (plaintext JSON or Linux `v10`/`v11` safeStorage AES-128-CBC).
pub fn import_keys_bin(
    electron_profile: &Path,
    secret_lookup: impl Fn(&str) -> Option<Vec<u8>>,
    mut sink: impl FnMut(&str, &str) -> Result<()>,
) -> Result<KeyMigrationReport> {
    let mut report = KeyMigrationReport::default();
    let path = electron_profile.join("store").join("auth").join("keys.bin");
    if !path.is_file() {
        return Ok(report);
    }
    let bytes = fs::read(&path)?;
    if bytes.is_empty() {
        return Ok(report);
    }

    let json_text = if bytes.starts_with(b"{") {
        report.was_plaintext = true;
        String::from_utf8(bytes).context("keys.bin is not valid UTF-8")?
    } else if bytes.starts_with(b"v10") || bytes.starts_with(b"v11") {
        let mut candidates: Vec<Vec<u8>> = Vec::new();
        for svc in [
            "Scoria Safe Storage",
            "Electron Safe Storage",
            "Chrome Safe Storage",
            "Chromium Safe Storage",
        ] {
            if let Some(sec) = secret_lookup(svc) {
                candidates.push(sec);
            }
            #[cfg(target_os = "macos")]
            if let Some(sec) = macos_keychain_secret(svc) {
                candidates.push(sec);
            }
        }
        if bytes.starts_with(b"v10") {
            candidates.push(b"peanuts".to_vec());
        }
        let mut decrypted = None;
        'outer: for secret in candidates {
            for iterations in [1u32, 1003u32] {
                let key = pbkdf2_hmac_sha1_16(&secret, b"saltysalt", iterations);
                let iv = [0x20u8; 16];
                if let Ok(plain) = aes128_cbc_decrypt(&key, &iv, &bytes[3..])
                    && let Ok(text) = String::from_utf8(plain)
                    && text.trim_start().starts_with('{')
                {
                    decrypted = Some(text);
                    break 'outer;
                }
            }
        }
        match decrypted {
            Some(t) => t,
            None => {
                report.unsupported_platform_ciphertext = true;
                return Ok(report);
            }
        }
    } else if let Some(plain) = try_windows_dpapi(&bytes)
        && let Ok(text) = String::from_utf8(plain)
        && text.trim_start().starts_with('{')
    {
        text
    } else {
        report.unsupported_platform_ciphertext = true;
        return Ok(report);
    };

    let parsed: BTreeMap<String, Value> = serde_json::from_str(&json_text)?;
    let allow: BTreeSet<&str> = PROVIDERS.iter().copied().collect();
    for (provider, val) in parsed {
        if allow.contains(provider.as_str())
            && let Some(key) = val.as_str()
            && !key.trim().is_empty()
        {
            sink(&provider, key.trim())?;
            report.imported_providers.push(provider);
        }
    }
    Ok(report)
}

// ---------------------------------------------------------------------------
// Minimal pure-Rust SHA-1, HMAC-SHA1, PBKDF2-HMAC-SHA1, and AES-128-CBC
// (for Linux Chromium/Electron safeStorage v10/v11 decryption with zero extra deps)
// ---------------------------------------------------------------------------

fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, &val) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&val.to_be_bytes());
    }
    out
}

fn hmac_sha1(key: &[u8], data: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let hashed = sha1(key);
        k[..20].copy_from_slice(&hashed);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = Vec::with_capacity(64 + data.len());
    let mut opad = Vec::with_capacity(64 + 20);
    for &b in &k {
        ipad.push(b ^ 0x36);
        opad.push(b ^ 0x5c);
    }
    ipad.extend_from_slice(data);
    let inner = sha1(&ipad);
    opad.extend_from_slice(&inner);
    sha1(&opad)
}

fn pbkdf2_hmac_sha1_16(password: &[u8], salt: &[u8], iterations: u32) -> [u8; 16] {
    let mut msg = Vec::with_capacity(salt.len() + 4);
    msg.extend_from_slice(salt);
    msg.extend_from_slice(&1u32.to_be_bytes());
    let mut u = hmac_sha1(password, &msg);
    let mut block = u;
    for _ in 1..iterations {
        u = hmac_sha1(password, &u);
        for (b, ub) in block.iter_mut().zip(u.iter()) {
            *b ^= *ub;
        }
    }
    block[..16].try_into().unwrap()
}

const INV_SBOX: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

const SBOX: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

fn xtime(x: u8) -> u8 {
    (x << 1) ^ (((x >> 7) & 1) * 0x1b)
}

fn gmul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        a = xtime(a);
        b >>= 1;
    }
    p
}

fn aes128_key_schedule(key: &[u8; 16]) -> [[u8; 16]; 11] {
    const RCON: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];
    let mut rk = [[0u8; 16]; 11];
    rk[0] = *key;
    for r in 1..=10 {
        let prev = rk[r - 1];
        let mut next = [0u8; 16];
        let t = [
            SBOX[prev[13] as usize] ^ RCON[r - 1],
            SBOX[prev[14] as usize],
            SBOX[prev[15] as usize],
            SBOX[prev[12] as usize],
        ];
        for i in 0..4 {
            next[i] = prev[i] ^ t[i];
        }
        for i in 4..16 {
            next[i] = prev[i] ^ next[i - 4];
        }
        rk[r] = next;
    }
    rk
}

fn aes128_decrypt_block(rk: &[[u8; 16]; 11], block: &[u8; 16]) -> [u8; 16] {
    let mut s = *block;
    for i in 0..16 {
        s[i] ^= rk[10][i];
    }
    for r in (1..=9).rev() {
        // InvShiftRows
        let t1 = s[1];
        s[1] = s[13];
        s[13] = s[9];
        s[9] = s[5];
        s[5] = t1;
        s.swap(2, 10);
        s.swap(6, 14);
        let t3 = s[3];
        s[3] = s[7];
        s[7] = s[11];
        s[11] = s[15];
        s[15] = t3;
        // InvSubBytes + AddRoundKey
        for i in 0..16 {
            s[i] = INV_SBOX[s[i] as usize] ^ rk[r][i];
        }
        // InvMixColumns
        for col in 0..4 {
            let i = col * 4;
            let [a0, a1, a2, a3] = [s[i], s[i + 1], s[i + 2], s[i + 3]];
            s[i] = gmul(a0, 0x0e) ^ gmul(a1, 0x0b) ^ gmul(a2, 0x0d) ^ gmul(a3, 0x09);
            s[i + 1] = gmul(a0, 0x09) ^ gmul(a1, 0x0e) ^ gmul(a2, 0x0b) ^ gmul(a3, 0x0d);
            s[i + 2] = gmul(a0, 0x0d) ^ gmul(a1, 0x09) ^ gmul(a2, 0x0e) ^ gmul(a3, 0x0b);
            s[i + 3] = gmul(a0, 0x0b) ^ gmul(a1, 0x0d) ^ gmul(a2, 0x09) ^ gmul(a3, 0x0e);
        }
    }
    // Final round
    let t1 = s[1];
    s[1] = s[13];
    s[13] = s[9];
    s[9] = s[5];
    s[5] = t1;
    s.swap(2, 10);
    s.swap(6, 14);
    let t3 = s[3];
    s[3] = s[7];
    s[7] = s[11];
    s[11] = s[15];
    s[15] = t3;
    for i in 0..16 {
        s[i] = INV_SBOX[s[i] as usize] ^ rk[0][i];
    }
    s
}

fn aes128_cbc_decrypt(key: &[u8; 16], iv: &[u8; 16], ciphertext: &[u8]) -> Result<Vec<u8>> {
    if ciphertext.is_empty() || !ciphertext.len().is_multiple_of(16) {
        bail!("Invalid AES-CBC ciphertext length");
    }
    let rk = aes128_key_schedule(key);
    let mut out = Vec::with_capacity(ciphertext.len());
    let mut prev = *iv;
    for block in ciphertext.as_chunks::<16>().0 {
        let dec = aes128_decrypt_block(&rk, block);
        for i in 0..16 {
            out.push(dec[i] ^ prev[i]);
        }
        prev = *block;
    }
    let pad = *out.last().unwrap() as usize;
    if pad == 0
        || pad > 16
        || out.len() < pad
        || !out[out.len() - pad..].iter().all(|&b| b as usize == pad)
    {
        bail!("Invalid PKCS#7 padding");
    }
    out.truncate(out.len() - pad);
    Ok(out)
}

#[cfg(target_os = "macos")]
fn macos_keychain_secret(service: &str) -> Option<Vec<u8>> {
    let output = std::process::Command::new("security")
        .args(["find-generic-password", "-w", "-s", service, "-a", "Scoria"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let trimmed = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!trimmed.is_empty()).then(|| trimmed.into_bytes())
}

#[cfg(target_os = "windows")]
fn try_windows_dpapi(ciphertext: &[u8]) -> Option<Vec<u8>> {
    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut core::ffi::c_void,
            p_prompt_struct: *mut core::ffi::c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }
    let Ok(len) = u32::try_from(ciphertext.len()) else {
        return None;
    };
    let in_blob = DataBlob {
        cb_data: len,
        pb_data: ciphertext.as_ptr().cast_mut(),
    };
    let mut out_blob = DataBlob {
        cb_data: 0,
        pb_data: core::ptr::null_mut(),
    };
    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            core::ptr::null_mut(),
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            0,
            &mut out_blob,
        )
    };
    if ok == 0 || out_blob.pb_data.is_null() {
        return None;
    }
    let plain = unsafe {
        core::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
    };
    unsafe {
        let _ = LocalFree(out_blob.pb_data.cast());
    }
    Some(plain)
}

#[cfg(not(target_os = "windows"))]
fn try_windows_dpapi(_ciphertext: &[u8]) -> Option<Vec<u8>> {
    None
}
