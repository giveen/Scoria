//! Original notification policy, transient unread counts and safe plain-text payloads.
use crate::store::Store;
pub mod native;
use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, OnceLock},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub on: bool,
    pub sound: bool,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            on: true,
            sound: true,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notification {
    pub key: String,
    pub title: String,
    pub body: String,
    pub sound: bool,
}
#[derive(Default)]
struct Unread {
    looking: BTreeSet<String>,
    counts: BTreeMap<String, u64>,
}
pub struct Notifications {
    store: Store,
    unread: Mutex<Unread>,
}
impl Notifications {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            unread: Mutex::new(Unread::default()),
        }
    }
    pub fn config(&self) -> Result<Config> {
        Ok(self
            .store
            .read("notify")?
            .map(serde_json::from_value)
            .transpose()?
            .unwrap_or_default())
    }
    pub fn set(&self, on: Option<bool>, sound: Option<bool>) -> Result<Config> {
        let value = self.store.update("notify", |before| {
            let mut value = before
                .filter(serde_json::Value::is_object)
                .unwrap_or_else(|| serde_json::json!(Config::default()));
            if let Some(on) = on {
                value["on"] = serde_json::json!(on);
            }
            if let Some(sound) = sound {
                value["sound"] = serde_json::json!(sound);
            }
            Ok(value)
        })?;
        let config: Config = serde_json::from_value(value)?;
        if !config.on {
            self.unread
                .lock()
                .map_err(|_| anyhow::anyhow!("Notification state unavailable"))?
                .counts
                .clear();
        }
        Ok(config)
    }
    pub fn looking(&self, keys: impl IntoIterator<Item = String>) -> Result<()> {
        let mut unread = self
            .unread
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification state unavailable"))?;
        unread.looking = keys.into_iter().collect();
        let seen = unread.looking.clone();
        unread.counts.retain(|key, _| !seen.contains(key));
        Ok(())
    }
    pub fn count(&self) -> Result<u64> {
        Ok(self
            .unread
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification state unavailable"))?
            .counts
            .values()
            .copied()
            .fold(0u64, u64::saturating_add))
    }
    pub fn unread(&self, key: &str) -> Result<u64> {
        Ok(self
            .unread
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification state unavailable"))?
            .counts
            .get(key)
            .copied()
            .unwrap_or(0))
    }
    pub fn replied(
        &self,
        key: &str,
        title: &str,
        text: &str,
        protected: bool,
        locked_label: &str,
    ) -> Result<Option<Notification>> {
        let config = self.config()?;
        if !config.on {
            return Ok(None);
        }
        let mut unread = self
            .unread
            .lock()
            .map_err(|_| anyhow::anyhow!("Notification state unavailable"))?;
        if unread.looking.contains(key) {
            return Ok(None);
        }
        let count = unread.counts.entry(key.to_owned()).or_default();
        *count = count.saturating_add(1);
        let title = clip(if protected { "" } else { title }, 60);
        let body = plain(if protected { locked_label } else { text });
        Ok(Some(Notification {
            key: key.into(),
            title: if title.is_empty() {
                "Scoria".into()
            } else {
                title
            },
            body: clip(&body, 180),
            sound: config.sound,
        }))
    }
}
const WS: &str = r"[\x09-\x0D \x{00A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}]";
fn patterns() -> &'static [Regex; 6] {
    static PATTERNS: OnceLock<[Regex; 6]> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            Regex::new(r"(?s)```.*?(```|$)").unwrap(),
            Regex::new(r"!\[[^\]]*\]\([^)]*\)").unwrap(),
            Regex::new(r"\[([^\]]+)\]\([^)]*\)").unwrap(),
            Regex::new(&format!(
                r"(?m)(^|[\r\x{{2028}}\x{{2029}}]){WS}{{0,3}}(\#{{1,6}}|>|[-*+]|[0-9]+[.)]){WS}+"
            ))
            .unwrap(),
            Regex::new(r"(\*\*|__|\*|_|`|~~)").unwrap(),
            Regex::new(&format!("{WS}+")).unwrap(),
        ]
    })
}
pub fn plain(text: &str) -> String {
    let p = patterns();
    let text = p[0].replace_all(text, " ");
    let text = p[1].replace_all(&text, " ");
    let text = p[2].replace_all(&text, "$1");
    let text = p[3].replace_all(&text, "$1");
    let text = p[4].replace_all(&text, "");
    p[5].replace_all(&text, " ").trim_matches(' ').to_owned()
}
pub fn clip(text: &str, most: usize) -> String {
    let words = patterns()[5]
        .replace_all(text, " ")
        .trim_matches(' ')
        .to_owned();
    if words.encode_utf16().count() <= most {
        return words;
    }
    format!(
        "{}…",
        crate::user_context::clip(&words, most.saturating_sub(1)).trim_end_matches(' ')
    )
}
