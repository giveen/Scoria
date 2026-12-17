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
        Value::Array(items) if items.is_empty() => Some(0.),
        Value::Array(items) if items.len() == 1 => number(&items[0]),
        _ => None,
    }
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
pub fn box_at(area: Area, config: &Config, zoom: f64) -> Area {
    let width = config.width * zoom;
    let height = config.height * zoom;
    let clamp = |n: f64, low: f64, high: f64| n.max(low).min(high.max(low));
    Area {
        x: clamp(
            area.x + area.width * config.fx - width / 2.,
            area.x,
            area.x + area.width - width,
        )
        .round(),
        y: clamp(
            area.y + area.height * config.fy - height / 2.,
            area.y,
            area.y + area.height - height,
        )
        .round(),
        width: width.round(),
        height: height.round(),
    }
}
