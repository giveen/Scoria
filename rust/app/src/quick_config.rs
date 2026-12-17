//! Source-compatible quick.json and shortcut validation. Linux geometry has no transparent margins.
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub on: bool,
    pub shortcut: String,
    pub startup: bool,
    pub width: f64,
    pub height: f64,
    pub fx: f64,
    pub fy: f64,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            on: true,
            shortcut: "Alt+Space".into(),
            startup: false,
            width: 380.,
            height: 540.,
            fx: 0.5,
            fy: 0.46,
        }
    }
}
impl Config {
    pub fn load(profile: &std::path::Path) -> Result<Self> {
        Self::from_value(
            &Store::new(profile.to_path_buf())
                .read("quick")?
                .unwrap_or(Value::Null),
        )
    }
    pub fn from_value(value: &Value) -> Result<Self> {
        let defaults = Self::default();
        let shortcut = value["shortcut"]
            .as_str()
            .filter(|s| valid_shortcut(s))
            .unwrap_or(&defaults.shortcut)
            .to_owned();
        let dimension = |key: &str, fallback: f64, low: f64| {
            number(&value[key])
                .filter(|n| *n != 0. && !n.is_nan())
                .unwrap_or(fallback)
                .clamp(low, 2000.)
                .round()
        };
        let share = |key: &str, fallback: f64| {
            value[key]
                .as_f64()
                .filter(|n| n.is_finite())
                .map(|n| n.clamp(0., 1.))
                .unwrap_or(fallback)
        };
        Ok(Self {
            on: value["on"] != false,
            shortcut,
            startup: truthy(&value["startup"]),
            width: dimension("width", 380., 340.),
            height: dimension("height", 540., 380.),
            fx: share("fx", 0.5),
            fy: share("fy", 0.46),
        })
    }
    pub fn save(&self, profile: PathBuf) -> Result<()> {
        Store::new(profile).write("quick", &serde_json::to_value(self)?)
    }
}
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::Bool(b) => Some(u8::from(*b).into()),
        Value::Null => Some(0.),
        Value::String(s) if s.trim().is_empty() => Some(0.),
        Value::String(s) => s.trim().parse().ok(),
        Value::Array(items) => number(&Value::String(array_string(items))),
        _ => None,
    }
}
fn array_string(items: &[Value]) -> String {
    items
        .iter()
        .map(|value| match value {
            Value::Null => String::new(),
            Value::String(value) => value.clone(),
            Value::Array(items) => array_string(items),
            Value::Object(_) => "[object Object]".into(),
            _ => value.to_string(),
        })
        .collect::<Vec<_>>()
        .join(",")
}
pub fn valid_shortcut(shortcut: &str) -> bool {
    if shortcut.len() > 60 {
        return false;
    }
    let mut parts: Vec<_> = shortcut.split('+').collect();
    let Some(key) = parts.pop() else {
        return false;
    };
    let function = key
        .strip_prefix('F')
        .and_then(|s| s.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n) && key == format!("F{n}"));
    let key_valid = function
        || (key.len() == 1
            && (key.as_bytes()[0].is_ascii_uppercase()
                || key.as_bytes()[0].is_ascii_digit()
                || r#"`-=[]\;',./"#.contains(key)))
        || [
            "Space",
            "Tab",
            "Enter",
            "Backspace",
            "Delete",
            "Insert",
            "Home",
            "End",
            "PageUp",
            "PageDown",
            "Up",
            "Down",
            "Left",
            "Right",
        ]
        .contains(&key);
    const MODIFIERS: &[&str] = &[
        "Command",
        "Control",
        "Ctrl",
        "Alt",
        "Option",
        "Shift",
        "Super",
        "Meta",
        "CommandOrControl",
        "CmdOrCtrl",
    ];
    key_valid
        && (function || !parts.is_empty())
        && parts
            .iter()
            .enumerate()
            .all(|(i, part)| MODIFIERS.contains(part) && !parts[..i].contains(part))
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
/// Source QuickChat.onShown keeps a busy or newly answered chat across a long absence.
pub fn renew_after_absence(has_chat: bool, busy: bool, unseen: bool, away_ms: u128) -> bool {
    has_chat && !busy && !unseen && away_ms > 10 * 60 * 1000
}
pub fn spot_of(area: Area, bounds: Area) -> (f64, f64) {
    (
        ((bounds.x + bounds.width / 2. - area.x) / area.width).clamp(0., 1.),
        ((bounds.y + bounds.height / 2. - area.y) / area.height).clamp(0., 1.),
    )
}
pub fn card_for(area: Area, bounds: Area, width: f64, height: f64, zoom: f64) -> (f64, f64) {
    let clamp = |n: f64, low: f64, high: f64| n.max(low).min(high.max(low));
    (
        clamp(width, 340., (area.x + area.width - bounds.x) / zoom).round(),
        clamp(height, 380., (area.y + area.height - bounds.y) / zoom).round(),
    )
}
pub fn box_at(area: Area, config: &Config, zoom: f64) -> Area {
    let width = config.width * zoom;
    let height = config.height * zoom;
    let clamp = |n: f64, low: f64, high: f64| n.max(low).min(high.max(low));
    let round = |n: f64| (n + 0.5).floor(); // JavaScript Math.round, including negative monitor coordinates.
    Area {
        x: round(clamp(
            area.x + area.width * config.fx - width / 2.,
            area.x,
            area.x + area.width - width,
        )),
        y: round(clamp(
            area.y + area.height * config.fy - height / 2.,
            area.y,
            area.y + area.height - height,
        )),
        width: width.round(),
        height: height.round(),
    }
}
