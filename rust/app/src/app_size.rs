//! Source desktop/size.js arithmetic; screen dimensions are logical work-area points.
use serde_json::Value;

pub const SIZES: [f64; 10] = [0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3.];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Choice {
    #[default]
    Auto,
    Manual(f64),
}
impl Choice {
    /// Source treats absent, malformed or invalid saved values as Auto.
    pub fn load(store: &crate::store::Store) -> Self {
        store
            .read("size")
            .ok()
            .flatten()
            .as_ref()
            .and_then(|saved| Self::from_value(&saved["choice"]))
            .unwrap_or_default()
    }
    /// Native checked persistence: callers apply only after this succeeds.
    pub fn save(self, store: &crate::store::Store) -> anyhow::Result<()> {
        anyhow::ensure!(
            Self::from_value(&self.value()) == Some(self),
            "Invalid app size"
        );
        store.write("size", &serde_json::json!({"choice":self.value()}))
    }
    pub fn from_value(value: &Value) -> Option<Self> {
        if value.as_str() == Some("auto") {
            Some(Self::Auto)
        } else {
            value
                .as_f64()
                .filter(|v| SIZES.contains(v))
                .map(Self::Manual)
        }
    }
    pub fn value(self) -> Value {
        match self {
            Self::Auto => Value::String("auto".into()),
            Self::Manual(value) => Value::from(value),
        }
    }
    pub fn zoom(self, room: Room) -> f64 {
        match self {
            Self::Auto => fit(room),
            Self::Manual(value) => value,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub width: f64,
    pub height: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}
/// Source only reclamps ordinary bounds when minima require growth, or split
/// would run off the display's right edge; an already oversized single window
/// is not otherwise moved or shrunk.
pub fn adjusted_bounds(bounds: Rect, area: Rect, min: Room, split: bool) -> Option<Rect> {
    if bounds.width < min.width
        || bounds.height < min.height
        || (split && bounds.x + bounds.width.max(min.width) > area.x + area.width)
    {
        let width = area.width.min(bounds.width.max(min.width));
        let height = area.height.min(bounds.height.max(min.height));
        Some(Rect {
            x: area.x.max(bounds.x.min(area.x + area.width - width)),
            y: area.y.max(bounds.y.min(area.y + area.height - height)),
            width,
            height,
        })
    } else {
        None
    }
}
pub fn fit(room: Room) -> f64 {
    (((room.width / 1920.).min(room.height / 1080.).clamp(1., 2.5) / 0.05).round() * 0.05 * 100.)
        .round()
        / 100.
}
pub fn minimum(zoom: f64, room: Room, split: bool) -> Room {
    let max_width = (room.width * 0.92).round();
    let single_width = (500. * zoom).round().min(max_width);
    Room {
        width: if split {
            (single_width * 2.).min(max_width)
        } else {
            single_width
        },
        height: (540. * zoom).round().min((room.height * 0.9).round()),
    }
}
pub fn initial(choice: Choice, room: Room, width: f64, height: f64) -> (f64, Room) {
    let zoom = choice.zoom(room);
    (
        zoom,
        Room {
            width: (width * zoom).round().min((room.width * 0.92).round()),
            height: (height * zoom).round().min((room.height * 0.92).round()),
        },
    )
}
pub fn step(now: f64, direction: f64) -> Option<Choice> {
    let next = if direction > 0. {
        SIZES.iter().copied().find(|value| *value > now + 0.001)
    } else {
        SIZES
            .iter()
            .rev()
            .copied()
            .find(|value| *value < now - 0.001)
    };
    next.map(Choice::Manual)
}
