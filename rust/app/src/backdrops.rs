//! Original Appearance chat pictures, with a native store for per-theme selections.
use crate::{attachments::AttachmentReader, store::Store};
use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, GenericImageView, ImageFormat, imageops::FilterType};
use serde::Serialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Cursor, path::PathBuf};

pub const MAX_PICTURES: usize = 12;
pub const MAX_SIDE: u32 = 2560;
pub const THUMB_SIDE: u32 = 120;

/// PictureSettings arrows act only on radio tiles, excluding Add and Remove.
pub fn next_tile<'a>(ids: &[&'a str], picked: &str, key: &str, on_tile: bool) -> Option<&'a str> {
    let step = match key {
        "ArrowRight" | "ArrowDown" => 1,
        "ArrowLeft" | "ArrowUp" => -1,
        _ => return None,
    };
    if !on_tile || ids.is_empty() {
        return None;
    }
    let at = ids
        .iter()
        .position(|id| *id == picked)
        .map_or(-1, |at| at as isize);
    Some(ids[(at + step).rem_euclid(ids.len() as isize) as usize])
}

#[derive(Default)]
pub struct Snapshot {
    pub items: Vec<Value>,
    pub picks: Value,
    pub pictures: BTreeMap<String, String>,
}
impl Snapshot {
    pub fn picked(&self, theme: &str) -> &str {
        self.picks[theme]
            .as_str()
            .filter(|id| self.items.iter().any(|item| item["id"] == *id))
            .unwrap_or_default()
    }
}
#[derive(Default, Serialize)]
pub struct Added {
    pub added: usize,
    pub bad: usize,
    pub left: usize,
}
#[derive(Clone)]
pub struct Backdrops {
    store: Store,
    reader: AttachmentReader,
}
impl Backdrops {
    pub fn new(store: Store, private_roots: Vec<PathBuf>) -> Self {
        Self {
            store,
            reader: AttachmentReader::new(private_roots),
        }
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        self.store.transaction(|tx| {
            let index = tx
                .read("backdrops/index")?
                .unwrap_or(json!({"version":1,"items":[]}));
            let items = items(&index);
            let mut pictures = BTreeMap::new();
            for item in &items {
                let id = item["id"].as_str().unwrap();
                if let Some(data) = tx
                    .read(&format!("backdrops/{id}"))?
                    .and_then(|value| value["data"].as_str().map(str::to_owned))
                {
                    pictures.insert(id.into(), data);
                }
            }
            Ok(Snapshot {
                items,
                picks: tx
                    .read("backdrops/picks")?
                    .unwrap_or(json!({"dark":"","light":""})),
                pictures,
            })
        })
    }
    pub fn metadata(&self) -> Result<(Vec<Value>, Value)> {
        self.store.transaction(|tx| {
            Ok((
                items(&tx.read("backdrops/index")?.unwrap_or(json!({"items":[]}))),
                tx.read("backdrops/picks")?
                    .unwrap_or(json!({"dark":"","light":""})),
            ))
        })
    }
    pub fn pick(&self, id: &str, theme: &str) -> Result<()> {
        check_theme(theme)?;
        self.store.transaction(|tx| {
            let index = tx.read("backdrops/index")?.unwrap_or(json!({"items":[]}));
            if !id.is_empty() && !items(&index).iter().any(|item| item["id"] == id) {
                bail!("This chat picture no longer exists");
            }
            let mut picks = tx
                .read("backdrops/picks")?
                .filter(Value::is_object)
                .unwrap_or(json!({"dark":"","light":""}));
            picks[theme] = json!(id);
            tx.write("backdrops/picks", &picks)
        })
    }
    pub fn remove(&self, id: &str) -> Result<()> {
        self.store.transaction(|tx| {
            let mut index = tx
                .read("backdrops/index")?
                .unwrap_or(json!({"version":1,"items":[]}));
            let mut kept = items(&index);
            if !kept.iter().any(|item| item["id"] == id) {
                return Ok(());
            }
            kept.retain(|item| item["id"] != id);
            let mut picks = tx
                .read("backdrops/picks")?
                .filter(Value::is_object)
                .unwrap_or(json!({"dark":"","light":""}));
            for theme in ["dark", "light"] {
                if picks[theme] == id {
                    picks[theme] = json!("");
                }
            }
            tx.write("backdrops/picks", &picks)?;
            index["items"] = json!(kept);
            tx.write("backdrops/index", &index)?;
            tx.remove(&format!("backdrops/{id}"))?;
            Ok(())
        })
    }
    pub fn add(&self, paths: &[PathBuf], theme: &str) -> Result<Added> {
        check_theme(theme)?;
        let mut result = Added::default();
        for path in paths {
            if self.metadata()?.0.len() >= MAX_PICTURES {
                break;
            }
            let made = match self.reader.read_picture(path).and_then(fit) {
                Ok(made) => made,
                Err(_) => {
                    result.bad += 1;
                    continue;
                }
            };
            let id = uuid::Uuid::new_v4().simple().to_string();
            let added = self.store.transaction(|tx| {
                let mut index = tx.read("backdrops/index")?.filter(Value::is_object).unwrap_or(json!({"version":1,"items":[]}));
                let mut kept = items(&index);
                if kept.len() >= MAX_PICTURES { return Ok(false); }
                tx.write(&format!("backdrops/{id}"), &json!({"version":1,"data":made.data}))?;
                kept.push(json!({"id":id,"thumb":made.thumb,"width":made.width,"height":made.height,"at":chrono::Utc::now().timestamp_millis()}));
                index["version"] = json!(1);
                index["items"] = json!(kept);
                tx.write("backdrops/index", &index)?;
                let mut picks = tx.read("backdrops/picks")?.filter(Value::is_object).unwrap_or(json!({"dark":"","light":""}));
                picks[theme] = json!(id);
                tx.write("backdrops/picks", &picks)?;
                Ok(true)
            })?;
            if added {
                result.added += 1;
            }
        }
        result.left = paths.len() - result.added - result.bad;
        Ok(result)
    }
}
fn check_theme(theme: &str) -> Result<()> {
    if !matches!(theme, "dark" | "light") {
        bail!("Unknown picture theme");
    }
    Ok(())
}
fn items(index: &Value) -> Vec<Value> {
    index["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| {
            item["id"].as_str().is_some_and(|id| {
                !id.is_empty()
                    && id.len() <= 64
                    && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
                    && !matches!(id, "index" | "picks")
            }) && item["thumb"].as_str().is_some_and(|url| !url.is_empty())
        })
        .cloned()
        .collect()
}
struct Fitted {
    data: String,
    thumb: String,
    width: u32,
    height: u32,
}
fn fit(image: DynamicImage) -> Result<Fitted> {
    let (width, height) = image.dimensions();
    let scale = (MAX_SIDE as f64 / width.max(height) as f64).min(1.);
    let w = ((width as f64 * scale).round() as u32).max(1);
    let h = ((height as f64 * scale).round() as u32).max(1);
    let side = width.min(height);
    let thumb = image
        .crop_imm((width - side) / 2, (height - side) / 2, side, side)
        .resize_exact(THUMB_SIDE, THUMB_SIDE, FilterType::Triangle);
    let full = if (w, h) == (width, height) {
        image
    } else {
        image.resize_exact(w, h, FilterType::Triangle)
    };
    Ok(Fitted {
        data: encode(&full)?,
        thumb: encode(&thumb)?,
        width: w,
        height: h,
    })
}
fn encode(image: &DynamicImage) -> Result<String> {
    let mut data = Cursor::new(Vec::new());
    // The installed image encoder produces lossless WebP; stored shape and decoded pixels remain compatible.
    image.write_to(&mut data, ImageFormat::WebP)?;
    Ok(format!(
        "data:image/webp;base64,{}",
        STANDARD.encode(data.into_inner())
    ))
}
