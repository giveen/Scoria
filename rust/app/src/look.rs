//! Source Look colors, legacy aliases and stable matching-color order.
use serde::Deserialize;
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Clone, Deserialize)]
pub struct Swatch {
    pub id: String,
    pub bg: Option<[u8; 3]>,
    pub fg: Option<[u8; 3]>,
}
#[derive(Deserialize)]
struct Data {
    bubbles: Vec<Swatch>,
    grounds: BTreeMap<String, Vec<Swatch>>,
    moved: Value,
    suits: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}
static DATA: LazyLock<Data> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../assets/look.json")).expect("recorded source Look data")
});
pub fn theme(choice: &str, system_dark: bool) -> &'static str {
    if choice == "light" || choice == "system" && !system_dark {
        "light"
    } else {
        "dark"
    }
}
pub fn options(part: &str, theme: &str) -> &'static [Swatch] {
    match part {
        "bubble" => &DATA.bubbles,
        "ground" => DATA.grounds.get(theme).map_or(&[], Vec::as_slice),
        _ => &[],
    }
}
pub fn pick<'a>(saved: &'a Value, theme: &str, part: &str) -> &'a str {
    let old = saved[theme][part].as_str().unwrap_or("stock");
    let aliases = if part == "ground" {
        &DATA.moved[part][theme]
    } else {
        &DATA.moved[part]
    };
    let id = aliases[old].as_str().unwrap_or(old);
    if options(part, theme).iter().any(|item| item.id == id) {
        id
    } else {
        "stock"
    }
}
/// Current row order follows the other row's selection, preserving its own order.
pub fn order(saved: &Value, theme: &str, part: &str) -> (Vec<&'static Swatch>, usize) {
    let options = options(part, theme);
    let Some(pairs) = DATA.suits.get(theme) else {
        return (vec![], 0);
    };
    let other = pick(
        saved,
        theme,
        if part == "bubble" { "ground" } else { "bubble" },
    );
    let first: Vec<&str> = if part == "bubble" {
        pairs
            .get(other)
            .map_or(vec![], |ids| ids.iter().map(String::as_str).collect())
    } else {
        options
            .iter()
            .filter(|item| {
                pairs
                    .get(&item.id)
                    .is_some_and(|ids| ids.iter().any(|id| id == other))
            })
            .map(|item| item.id.as_str())
            .collect()
    };
    let mut result: Vec<_> = options.first().into_iter().collect();
    result.extend(
        first
            .iter()
            .filter_map(|id| options.iter().find(|item| item.id == *id)),
    );
    let forward = result.len().saturating_sub(1);
    result.extend(
        options
            .iter()
            .skip(1)
            .filter(|item| !first.contains(&item.id.as_str())),
    );
    (result, forward)
}
pub fn arrow(saved: &Value, theme: &str, part: &str, key: &str) -> Option<&'static str> {
    let step = match key {
        "ArrowRight" | "ArrowDown" => 1,
        "ArrowLeft" | "ArrowUp" => -1,
        _ => return None,
    };
    let (order, _) = order(saved, theme, part);
    if order.is_empty() {
        return None;
    }
    let current = pick(saved, theme, part);
    let at = order
        .iter()
        .position(|item| item.id == current)
        .map_or(-1, |at| at as isize);
    Some(&order[(at + step).rem_euclid(order.len() as isize) as usize].id)
}
pub fn rgb([r, g, b]: [u8; 3]) -> u32 {
    (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
}
