//! Context budgets and memory levels matching src/ui/economy.js.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const STOPS: [u64; 6] = [0, 500_000, 300_000, 200_000, 150_000, 100_000];
pub const COMPACT_AT: [f64; 6] = [0.75, 0.8, 0.85, 0.9, 0.95, 0.];
pub const ROOM: u64 = 48_000;
const FULL: f64 = 0.9;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Economy {
    pub version: u32,
    pub value: u64,
    pub ghost: u8,
    pub compact_at: f64,
}
impl Default for Economy {
    fn default() -> Self {
        Self {
            version: 2,
            value: 0,
            ghost: 0,
            compact_at: FULL,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
pub struct Plan {
    pub limit: u64,
    pub window: u64,
    pub value: u64,
    pub base: u64,
    pub step: u64,
    pub by: &'static str,
    pub on: bool,
    pub manual: bool,
}
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ghost {
    pub record: u64,
    pub words: u64,
    pub turns: usize,
    pub kept: f64,
    pub kept_most: u64,
    pub tail: u64,
}

impl Economy {
    pub fn load(store: &crate::store::Store) -> anyhow::Result<Self> {
        let value = store.read("economy")?.unwrap_or(Value::Null);
        Ok(Self::from_value(&value))
    }
    pub fn from_value(value: &Value) -> Self {
        if value["version"] != 2 {
            return Self::default();
        }
        let ghost = value["ghost"]
            .as_u64()
            .filter(|ghost| matches!(ghost, 1 | 2))
            .unwrap_or(0) as u8;
        Self {
            version: 2,
            value: size(&value["value"]),
            ghost,
            compact_at: value["compactAt"]
                .as_f64()
                .filter(|share| COMPACT_AT.contains(share))
                .unwrap_or(FULL),
        }
    }
    pub fn save(&self, store: &crate::store::Store) -> anyhow::Result<()> {
        store.write("economy", &serde_json::to_value(self)?)
    }
    pub fn set(&mut self, value: u64, ghost: u8) {
        self.ghost = if Self::ghost(ghost).is_some() {
            ghost
        } else {
            0
        };
        self.value = if self.ghost > 0 { 0 } else { value };
    }
    pub fn ghost(level: u8) -> Option<Ghost> {
        match level {
            1 => Some(Ghost {
                record: 80_000,
                words: 3000,
                turns: 4,
                kept: 0.15,
                kept_most: 30_000,
                tail: 30_000,
            }),
            2 => Some(Ghost {
                record: 120_000,
                words: 6000,
                turns: 6,
                kept: 0.2,
                kept_most: 45_000,
                tail: 50_000,
            }),
            _ => None,
        }
    }
    pub fn record_tokens(chars: u64) -> u64 {
        (chars as f64 / 3.3).ceil() as u64
    }
    pub fn summary_tokens(level: u8) -> u64 {
        Self::ghost(level)
            .map(|ghost| (ghost.words as f64 * 2.2).ceil() as u64)
            .unwrap_or(0)
    }
    pub fn ghost_fits(level: u8, window: u64, base: u64, record_chars: u64) -> bool {
        let Some(ghost) = Self::ghost(level) else {
            return false;
        };
        if window == 0 {
            return false;
        }
        let grown = base
            .saturating_add(Self::record_tokens(ghost.record))
            .saturating_sub(Self::record_tokens(record_chars.min(ghost.record)));
        let need = grown as f64
            + Self::summary_tokens(level) as f64
            + (window as f64 * ghost.kept).min(ghost.kept_most as f64)
            + ROOM as f64;
        need <= window as f64 * FULL
    }
    pub fn ghost_extra(level: u8) -> u64 {
        Self::ghost(level)
            .map(|ghost| Self::record_tokens(ghost.record) - Self::record_tokens(40_000))
            .unwrap_or(0)
    }
    pub fn step(model: &Value, listing: &Value) -> u64 {
        if matches!(
            model["provider"].as_str(),
            Some("chatgpt" | "opencode-go" | "copilot" | "antigravity")
        ) {
            return 0;
        }
        model["steps"]
            .as_array()
            .or_else(|| listing["steps"].as_array())
            .and_then(|steps| {
                steps
                    .iter()
                    .filter_map(Value::as_u64)
                    .find(|step| *step >= 64_000)
            })
            .unwrap_or(0)
    }
    pub fn under(step: u64) -> u64 {
        step.saturating_sub(3000.max((step as f64 * 0.03).round() as u64))
    }
    pub fn limit(
        &self,
        model: &Value,
        value: u64,
        window: u64,
        base: u64,
        listing: &Value,
    ) -> Plan {
        let full = (window as f64
            * if self.compact_at > 0. {
                self.compact_at
            } else {
                FULL
            })
        .floor() as u64;
        let mut plan = Plan {
            limit: full,
            window,
            value,
            base,
            step: 0,
            by: "window",
            on: false,
            manual: self.compact_at == 0.,
        };
        if value == 0 {
            return plan;
        }
        let step = Self::step(model, listing);
        let need = value.max(base.saturating_add(ROOM));
        plan.step = step;
        if need < plan.limit {
            plan.limit = need;
            plan.by = if need > value { "base" } else { "value" };
        }
        let under = Self::under(step);
        if under > 0 && under.saturating_sub(base) >= 24_000 && under < plan.limit {
            plan.limit = under;
            plan.by = "step";
        }
        plan.on = plan.limit < full;
        plan
    }
    pub fn price(model: &Value, listing: &Value) -> Option<Value> {
        if model.is_null() {
            return None;
        }
        match model["provider"].as_str() {
            Some("local" | "custom") => None,
            Some("chatgpt" | "opencode-go" | "copilot" | "antigravity") => Some(
                json!({"kind":"limit","price":{"in":1.,"hit":0.05,"write":1.,"out":5.,"over":[]}}),
            ),
            _ => {
                let price = if model["price"].is_object() {
                    &model["price"]
                } else {
                    &listing["price"]
                };
                let known = price["in"].as_f64().is_some_and(|input| input > 0.);
                Some(
                    json!({"kind":"money","known":known,"price":if known{price.clone()}else{json!({"in":1.,"hit":0.1,"write":1.,"out":4.,"over":[]})}}),
                )
            }
        }
    }
    pub fn session(price: &Value, limit: u64, base: u64) -> f64 {
        let at = |prompt: u64| {
            let tier = price["over"].as_array().and_then(|tiers| {
                tiers
                    .iter()
                    .rev()
                    .find(|tier| tier["at"].as_u64().is_some_and(|at| prompt > at))
            });
            let number = |key: &str| {
                tier.and_then(|tier| tier[key].as_f64())
                    .or_else(|| price[key].as_f64())
            };
            let input = number("in").unwrap_or(0.);
            (
                number("hit").unwrap_or(input / 10.),
                number("write").unwrap_or(input),
                number("out").unwrap_or(input * 4.),
            )
        };
        let mut context = base.saturating_add(2000);
        let mut cached = base;
        let mut total = 0.;
        for _ in 0..300 {
            if context >= limit {
                let (hit, write, out) = at(context);
                total += cached as f64 * hit + (context - cached) as f64 * write + 6000. * out;
                context = base.saturating_add(16_000);
                cached = base;
            }
            let (hit, write, out) = at(context);
            total += cached as f64 * hit + (context - cached) as f64 * write + 1000. * out;
            cached = context;
            context = context.saturating_add(4000);
        }
        total
    }
    pub fn saving(
        &self,
        model: &Value,
        value: u64,
        window: u64,
        base: u64,
        listing: &Value,
    ) -> Option<Value> {
        let priced = Self::price(model, listing)?;
        let plan = self.limit(model, value, window, base, listing);
        if !plan.on {
            return None;
        }
        let system = 18_000.max(base);
        let times = Self::session(
            &priced["price"],
            (window as f64 * FULL).floor() as u64,
            system,
        ) / Self::session(&priced["price"], plan.limit, system);
        Some(json!({"times":times,"kind":priced["kind"],"plan":plan}))
    }
}

fn size(value: &Value) -> u64 {
    let number = value
        .as_f64()
        .or_else(|| value.as_str().and_then(|value| value.trim().parse().ok()))
        .unwrap_or(0.);
    if number.is_finite() {
        number.max(0.).round() as u64
    } else {
        0
    }
}
