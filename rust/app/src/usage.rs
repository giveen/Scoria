//! Original usage.json ledger: append each completed provider request once, never rebuild from chats.
use crate::{localization::js_truthy, store::Store};
use anyhow::{Context, Result, bail};
use chrono::{Days, Local, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const PROVIDERS: [&str; 12] = [
    "chatgpt",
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
pub fn blank() -> Value {
    json!({"version":1,"since":0,"days":{},"names":{},"rates":{}})
}
#[derive(Clone)]
pub struct Usage(pub Store);
impl std::fmt::Debug for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Usage")
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Total {
    pub input: f64,
    pub cached: f64,
    pub written: f64,
    pub output: f64,
    pub requests: f64,
    pub tokens: f64,
    pub models: BTreeMap<String, f64>,
}
pub struct Ledger {
    pub data: Value,
    pub days: BTreeMap<String, BTreeMap<String, [f64; 5]>>,
}
fn number(value: &Value) -> Result<f64> {
    if value.is_null() {
        Ok(0.)
    } else {
        value.as_f64().context("Usage count is not numeric")
    }
}
pub fn parts(value: &Value) -> Result<Option<[f64; 4]>> {
    if !js_truthy(value) {
        return Ok(None);
    }
    let input = number(&value["prompt_tokens"])?;
    let output = number(&value["completion_tokens"])?;
    if input == 0. && output == 0. {
        return Ok(None);
    }
    let cached = value
        .get("cached_tokens")
        .filter(|v| !v.is_null())
        .or_else(|| {
            value
                .get("prompt_cache_hit_tokens")
                .filter(|v| !v.is_null())
        })
        .or_else(|| value.pointer("/prompt_tokens_details/cached_tokens"));
    Ok(Some([
        input,
        number(cached.unwrap_or(&Value::Null))?.min(input),
        number(&value["written_tokens"])?,
        output,
    ]))
}
impl Usage {
    pub fn read(&self) -> Result<Ledger> {
        Ledger::from_value(self.0.read("usage")?.unwrap_or_else(blank))
    }
    pub fn record(&self, provider: &str, model: &str, name: &str, value: &Value) -> Result<()> {
        self.record_at(
            provider,
            model,
            name,
            value,
            Local::now().date_naive(),
            chrono::Utc::now().timestamp_millis(),
        )
    }
    pub fn record_at(
        &self,
        provider: &str,
        model: &str,
        name: &str,
        value: &Value,
        day: NaiveDate,
        at: i64,
    ) -> Result<()> {
        self.record_values(provider, model, name, (value, &Value::Null), day, at)
    }
    pub fn record_response(
        &self,
        provider: &str,
        model: &str,
        name: &str,
        result: &Value,
    ) -> Result<()> {
        self.record_response_at(
            provider,
            model,
            name,
            result,
            Local::now().date_naive(),
            chrono::Utc::now().timestamp_millis(),
        )
    }
    pub fn record_response_at(
        &self,
        provider: &str,
        model: &str,
        name: &str,
        result: &Value,
        day: NaiveDate,
        at: i64,
    ) -> Result<()> {
        self.record_values(
            provider,
            model,
            name,
            (&result["usage"], &result["rateLimits"]),
            day,
            at,
        )
    }
    pub fn rates(&self, provider: &str, value: &Value) -> Result<()> {
        self.record_values(
            provider,
            "",
            "",
            (&Value::Null, value),
            Local::now().date_naive(),
            chrono::Utc::now().timestamp_millis(),
        )
    }
    fn record_values(
        &self,
        provider: &str,
        model: &str,
        name: &str,
        values: (&Value, &Value),
        day: NaiveDate,
        at: i64,
    ) -> Result<()> {
        if !PROVIDERS.contains(&provider) {
            return Ok(());
        }
        let counts = if model.is_empty() {
            None
        } else {
            parts(values.0)?
        };
        let rates = crate::rate_limits::clean(values.1, at);
        if counts.is_none() && rates.is_none() {
            return Ok(());
        }
        let id = format!("{provider}|{model}");
        self.0.update("usage", |saved| {
            let mut ledger = Ledger::from_value(saved.unwrap_or_else(blank))?;
            if let Some([input, cached, written, output]) = counts {
                let row = ledger
                    .days
                    .entry(day.to_string())
                    .or_default()
                    .entry(id.clone())
                    .or_default();
                for (sum, amount) in row.iter_mut().zip([input, cached, written, output, 1.]) {
                    *sum += amount;
                    if !sum.is_finite() {
                        bail!("Usage count overflow");
                    }
                }
                if !js_truthy(&ledger.data["since"]) {
                    ledger.data["since"] = json!(at);
                }
                if !name.is_empty() {
                    ledger.data["names"]
                        .as_object_mut()
                        .context("Usage names are malformed")?
                        .insert(id, name.into());
                }
                ledger.data["days"] = serde_json::to_value(ledger.days)?;
            }
            if let Some(rates) = rates {
                ledger.data["rates"]
                    .as_object_mut()
                    .context("Usage rates are malformed")?
                    .insert(provider.into(), rates);
            }
            Ok(ledger.data)
        })?;
        Ok(())
    }
}
impl Ledger {
    pub fn from_value(value: Value) -> Result<Self> {
        let mut data = if value["version"] == 1 {
            value
        } else {
            blank()
        };
        for key in ["days", "names", "rates"] {
            if data.get(key).is_none() {
                data[key] = json!({});
            }
            if !data[key].is_object() {
                bail!("Usage {key} are malformed");
            }
        }
        let days = serde_json::from_value(data["days"].clone())
            .context("Usage daily counts are malformed")?;
        Ok(Self { data, days })
    }
    pub fn between(&self, from: &str, to: &str) -> BTreeMap<String, Total> {
        let mut totals = BTreeMap::<String, Total>::new();
        for (day, rows) in &self.days {
            if day.as_str() < from || day.as_str() > to {
                continue;
            }
            for (id, row) in rows {
                let Some((provider, _)) = id.split_once('|') else {
                    continue;
                };
                let total = totals.entry(provider.into()).or_default();
                total.input += row[0];
                total.cached += row[1];
                total.written += row[2];
                total.output += row[3];
                total.requests += row[4];
                total.tokens += row[0] + row[3];
                *total.models.entry(id.clone()).or_default() += row[0] + row[3];
            }
        }
        totals
    }
    pub fn totals(&self, days: u64, today: NaiveDate) -> BTreeMap<String, Total> {
        let from = if days > 0 {
            today
                .checked_sub_days(Days::new(days - 1))
                .unwrap_or(NaiveDate::MIN)
                .to_string()
        } else {
            String::new()
        };
        self.between(&from, "9999")
    }
    pub fn day(&self, day: NaiveDate) -> BTreeMap<String, f64> {
        self.between(&day.to_string(), &day.to_string())
            .into_iter()
            .map(|(id, total)| (id, total.tokens))
            .collect()
    }
    pub fn daily(&self, count: u64, today: NaiveDate) -> Vec<(NaiveDate, BTreeMap<String, f64>)> {
        (0..count)
            .rev()
            .filter_map(|back| today.checked_sub_days(Days::new(back)))
            .map(|day| (day, self.day(day)))
            .collect()
    }
    pub fn months(&self) -> Vec<String> {
        let mut months = self
            .days
            .keys()
            .filter_map(|day| day.get(..7).map(str::to_owned))
            .collect::<Vec<_>>();
        months.sort();
        months.dedup();
        months
    }
    pub fn name(&self, id: &str) -> String {
        self.data["names"][id]
            .as_str()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| id.split_once('|').map(|(_, model)| model).unwrap_or(id))
            .into()
    }
}
