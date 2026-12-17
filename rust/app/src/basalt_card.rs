//! Presentation values used by the original Basalt settings card.
use serde_json::{Value, json};

fn n(value: &Value) -> Option<f64> {
    value.as_f64().filter(|value| value.is_finite())
}
fn fixed(value: f64, digits: u32) -> String {
    if value.abs() >= 1e21 {
        return crate::js_value::string(&json!(value));
    }
    let bits = value.abs().to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let mantissa = (bits & ((1u64 << 52) - 1)) | if exponent == 0 { 0 } else { 1u64 << 52 };
    let product = u128::from(mantissa) * 10u128.pow(digits);
    let shift = 52 - (exponent.max(1) - 1023);
    let rounded = if shift <= 0 {
        product << -shift
    } else if shift >= 128 {
        0
    } else {
        (product >> shift) + u128::from(product & ((1u128 << shift) - 1) >= 1u128 << (shift - 1))
    };
    let sign = if value < 0. { "-" } else { "" };
    if digits == 0 {
        format!("{sign}{rounded}")
    } else {
        let scale = 10u128.pow(digits);
        format!(
            "{sign}{}.{:0width$}",
            rounded / scale,
            rounded % scale,
            width = digits as usize
        )
    }
}
fn plain(value: f64) -> String {
    if value.abs() < 1e21 && value.fract() == 0. {
        fixed(value, 0)
    } else {
        crate::js_value::string(&json!(value))
    }
}
pub fn number(value: Option<f64>, digits: u32) -> String {
    let Some(value) = value.filter(|value| value.is_finite()) else {
        return "—".into();
    };
    if value >= 1e6 {
        format!("{}M", fixed(value / 1e6, 1))
    } else if value >= 1e3 {
        format!("{}K", fixed(value / 1e3, 1))
    } else {
        fixed(value, digits.min(1))
    }
}
pub fn bytes(value: Option<f64>) -> String {
    let Some(value) = value.filter(|value| value.is_finite() && *value > 0.) else {
        return "—".into();
    };
    if value >= 1024f64.powi(3) {
        format!("{} GB", fixed(value / 1024f64.powi(3), 1))
    } else {
        format!("{} MB", fixed(value / 1024f64.powi(2), 0))
    }
}
pub fn metrics(response: &Value) -> Value {
    let m = &response["metrics"];
    if response["ok"] != true || !m.is_object() {
        return json!({"live":false});
    }
    let get = |key: &str| n(&m[key]);
    let prompt = get("promptTokens");
    let hits = get("prefixHitTokens");
    let hit = if let (Some(prompt), Some(hits)) = (prompt.filter(|value| *value > 0.), hits) {
        format!("{}% hit", fixed((hits / prompt * 100.).min(100.), 0))
    } else {
        "—".into()
    };
    let mut cache = Vec::new();
    if let Some(parked) = get("cacheParked") {
        cache.push(format!("{} parked", plain(parked)))
    };
    if get("cacheBytes").is_some_and(|value| value > 0.) {
        cache.push(bytes(get("cacheBytes")))
    };
    if cache.is_empty() && hits.is_some() && prompt.is_some_and(|value| value > 0.) {
        cache.push(format!(
            "{} / {} reused",
            number(hits, 0),
            number(prompt, 0)
        ))
    }
    let mut gpu = Vec::new();
    if let Some(util) = get("gpuUtilRatio") {
        gpu.push(format!("{}% util", fixed(util * 100., 0)))
    };
    if let Some(temp) = get("gpuTempC") {
        gpu.push(format!("{}°C", fixed(temp, 0)))
    };
    if let Some(power) = get("gpuPowerWatts") {
        gpu.push(format!("{} W", fixed(power, 0)))
    };
    let percent = |used: &str, total: &str| {
        if get(total).is_some_and(|value| value > 0.) {
            (get(used).unwrap_or(0.) / get(total).unwrap() * 100.).min(100.)
        } else {
            0.
        }
    };
    let gpu_pct = percent("gpuMemUsedBytes", "gpuMemTotalBytes");
    let ram_pct = percent("ramUsedBytes", "ramTotalBytes");
    let memory = |used: &str, total: &str| {
        if get(total).is_some_and(|value| value > 0.) {
            format!("{} / {}", bytes(get(used)), bytes(get(total)))
        } else {
            "—".into()
        }
    };
    json!({"live":true,"values":{"tps":get("decodeTps").map(|value|format!("{} tok/s",fixed(value,1))).unwrap_or_else(||"—".into()),"req":format!("{} active · {} queued",plain(get("running").unwrap_or(0.)),plain(get("waiting").unwrap_or(0.))),"cache":hit,"tokens":format!("{} in · {} out",number(prompt,0),number(get("genTokens"),0)),"gpu":memory("gpuMemUsedBytes","gpuMemTotalBytes"),"ram":memory("ramUsedBytes","ramTotalBytes")},"sub":{"tps-sub":get("prefillTps").map(|value|format!("Prefill {} tok/s",fixed(value,0))).unwrap_or_default(),"req-sub":get("ttftAvgMs").map(|value|format!("Avg TTFT {} ms",fixed(value,0))).unwrap_or_else(||"No TTFT samples yet".into()),"cache-sub":cache.join(" · "),"tokens-sub":hits.map(|value|format!("{} cached",number(Some(value),0))).unwrap_or_default(),"gpu-sub":gpu.join(" · "),"ram-sub":if get("ramTotalBytes").is_some_and(|value|value>0.){format!("{}% used",fixed(ram_pct,0))}else{String::new()}},"bars":{"gpu-bar":format!("{}%",fixed(gpu_pct,1)),"ram-bar":format!("{}%",fixed(ram_pct,1))}})
}
pub fn models(response: &Value) -> Vec<Value> {
    if response["ok"] != true {
        return Vec::new();
    }
    response.pointer("/data/models").and_then(Value::as_array).into_iter().flatten().map(|item|{
        let state=item.pointer("/status/value").filter(|value|crate::js_value::truthy(value)).map(crate::js_value::string).unwrap_or_else(||"unloaded".into());
        json!({"id":item["id"],"state":state,"loaded":matches!(state.as_str(),"loaded"|"loading"),"disabled":state=="loading"})
    }).collect()
}
pub fn reserve(raw: &str) -> Result<Option<f64>, &'static str> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    crate::js_value::numeric(Some(&json!(raw)))
        .filter(|value| value.is_finite())
        .map(|value| Some(value.round().max(0.)))
        .ok_or("invalid-vram")
}
