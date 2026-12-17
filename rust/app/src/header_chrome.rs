//! Source IconButton motion and SidePanels geometry in logical design units.
//!
//! These are presentation values; tool, conversation and window ownership remain
//! with the app controllers.
pub mod notes;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct Spring {
    pub position: f64,
    pub velocity: f64,
}
impl Spring {
    fn step(&mut self, goal: f64, stiffness: f64, damping: f64, dt: f64, reduced: bool) -> bool {
        if reduced {
            self.position = goal;
            self.velocity = 0.;
            return false;
        }
        let dt = dt.clamp(0., 0.032);
        let steps = (dt / 0.008).ceil().max(1.) as usize;
        let h = dt / steps as f64;
        for _ in 0..steps {
            self.velocity += ((goal - self.position) * stiffness - self.velocity * damping) * h;
            self.position += self.velocity * h;
        }
        if (goal - self.position).abs() > 0.0005 || self.velocity.abs() > 0.002 {
            true
        } else {
            self.position = goal;
            self.velocity = 0.;
            false
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Icon {
    Search,
    Add,
    Temporary,
    Sidebar,
    Browser,
    Close,
    Settings,
    Usage,
    Split,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
pub struct Motion {
    pub press: Spring,
    pub effect: Spring,
    pub state: Spring,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub hover: bool,
    pub down: bool,
    pub disabled: bool,
    /// Sidebar collapsed, Browser open, or Usage active.
    pub active: bool,
}
impl Motion {
    pub fn snap(&mut self, icon: Icon, active: bool) {
        if matches!(icon, Icon::Sidebar | Icon::Browser) {
            self.state = Spring {
                position: f64::from(active),
                velocity: 0.,
            };
        }
    }
    pub fn tick(&mut self, icon: Icon, target: Target, dt: f64, reduced: bool) -> bool {
        let hover = f64::from(target.hover && !target.disabled);
        let mut moving = self
            .press
            .step(f64::from(target.down), 230., 27., dt, reduced);
        let (goal, stiffness, damping) = match icon {
            Icon::Search => (if reduced { 0. } else { hover }, 230., 27.),
            Icon::Add | Icon::Close | Icon::Settings => {
                (if reduced { 0. } else { hover }, 170., 22.)
            }
            Icon::Sidebar => (
                if reduced {
                    0.
                } else {
                    hover * if target.active { 1. } else { -1. }
                },
                230.,
                27.,
            ),
            Icon::Browser => (if reduced { 0. } else { hover }, 170., 19.),
            Icon::Usage => (
                if reduced {
                    0.
                } else {
                    hover.max(f64::from(target.active))
                },
                150.,
                13.,
            ),
            Icon::Temporary | Icon::Split => (0., 230., 27.),
        };
        moving |= self.effect.step(goal, stiffness, damping, dt, reduced);
        if matches!(icon, Icon::Sidebar | Icon::Browser) {
            let (k, c) = if icon == Icon::Sidebar {
                (120., 20.)
            } else {
                (170., 24.)
            };
            moving |= self.state.step(f64::from(target.active), k, c, dt, reduced);
        }
        moving
    }
    pub fn split_x(self) -> f64 {
        52. - 11. * self.state.position + 3. * self.effect.position
    }
    pub fn meridian_rx(self) -> f64 {
        (10. * (std::f64::consts::PI * self.effect.position).cos().abs()).max(0.1)
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct WorkspaceMotion {
    pub x: Spring,
    pub width: Spring,
    pub magnet: Spring,
    pub press: Spring,
}
impl WorkspaceMotion {
    pub fn new(x: f64, width: f64) -> Self {
        Self {
            x: Spring {
                position: x,
                velocity: 0.,
            },
            width: Spring {
                position: width,
                velocity: 0.,
            },
            ..Self::default()
        }
    }
    pub fn tick(
        &mut self,
        rect: (f64, f64),
        hover: Option<bool>,
        pressed: bool,
        dt: f64,
        reduced: bool,
    ) -> bool {
        if reduced {
            *self = Self::new(rect.0, rect.1);
            return false;
        }
        fn step(s: &mut Spring, goal: f64, k: f64, c: f64, dt: f64) -> bool {
            let dt = dt.clamp(0.001, 0.05);
            let steps = (dt / 0.008).ceil().max(1.) as usize;
            let h = dt / steps as f64;
            for _ in 0..steps {
                s.velocity += ((goal - s.position) * k - s.velocity * c) * h;
                s.position += s.velocity * h;
            }
            if (goal - s.position).abs() < 0.02 && s.velocity.abs() < 0.08 {
                s.position = goal;
                s.velocity = 0.;
                false
            } else {
                true
            }
        }
        let mut moving = step(&mut self.x, rect.0, 440., 30., dt);
        moving |= step(&mut self.width, rect.1, 440., 30., dt);
        moving |= step(
            &mut self.magnet,
            hover.map_or(0., |right| if right { 2.4 } else { -2.4 }),
            320.,
            28.,
            dt,
        );
        moving |= step(&mut self.press, f64::from(pressed), 520., 34., dt);
        moving
    }
    pub fn bar(self, reduced: bool) -> (f64, f64, f64) {
        let stretch = if reduced {
            0.
        } else {
            (self.x.velocity.abs() * 0.00055).min(0.42)
        };
        let press = if reduced { 0. } else { self.press.position };
        (
            ((self.x.position + self.magnet.position) * 100.).round() / 100.,
            (self.width.position.max(0.) * 100.).round() / 100.,
            ((1. + stretch) * (1. - press * 0.08) * 10000.).round() / 10000.,
        )
    }
}

/// Source default grows with the viewport; only explicit overrides clamp to 200..420.
pub fn sidebar_width(viewport: f32, manual: Option<f32>) -> f32 {
    manual.filter(|v| v.is_finite() && *v != 0.).map_or_else(
        || (viewport.max(0.) * 0.173).round().max(240.),
        |v| v.clamp(200., 420.),
    )
}

/// Matches `!note.done && String(note.text || '').trim()` without reading storage.
pub fn unfinished_notes(body: &Value) -> usize {
    body["items"].as_array().map_or(0, |items| {
        items
            .iter()
            .filter(|note| {
                !crate::localization::js_truthy(&note["done"])
                    && crate::localization::js_truthy(&note["text"])
                    && !crate::js_value::trim(&crate::js_value::string(&note["text"])).is_empty()
            })
            .count()
    })
}

/// Rasterize only the unchanged Source SVG plus its original animated attributes.
/// The caller retains at most one image per control, avoiding an unbounded atlas
/// of unique SVG paths during animation.
pub fn svg(
    icon: Icon,
    motion: Motion,
    pixels: f32,
    color: u32,
    opacity: f32,
    live: bool,
) -> String {
    static ICONS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    let icons = ICONS.get_or_init(|| {
        serde_json::from_str(include_str!("../../assets/header-icons.json"))
            .expect("reviewed Source header icons")
    });
    let key = match icon {
        Icon::Search => "search",
        Icon::Add => "add",
        Icon::Temporary => "temporary",
        Icon::Sidebar => "sidebar",
        Icon::Browser => "browser",
        Icon::Close => "close",
        Icon::Settings => "settings",
        Icon::Usage => "usage",
        Icon::Split => "split",
    };
    let mut svg = icons[key]
        .clone()
        .replace("currentColor", &format!("#{:06x}", color & 0xffffff))
        .replace("var(--icon-stroke, 5.5)", "5.5");
    let root = svg.find('>').expect("SVG root");
    let stroke = if svg[..root].contains("stroke-width=") {
        ""
    } else {
        " stroke-width=\"5.5\""
    };
    svg.insert_str(
        root,
        &format!(
            " width=\"{pixels}\" height=\"{pixels}\"{stroke} opacity=\"{}\"",
            opacity.clamp(0., 1.)
        ),
    );
    if icon != Icon::Split {
        attribute(
            &mut svg,
            "glyph",
            "transform",
            &format!("translate(0 {})", motion.press.position * 2.),
        );
        attribute(
            &mut svg,
            "glyph",
            "opacity",
            &(1. - motion.press.position * 0.3).to_string(),
        );
    }
    let value = motion.effect.position;
    match icon {
        Icon::Search => attribute(
            &mut svg,
            "lens",
            "transform",
            &format!("rotate({} 54.5 54.5)", -14. * value),
        ),
        Icon::Add => attribute(
            &mut svg,
            "plus",
            "transform",
            &format!("rotate({} 60 60)", 90. * value),
        ),
        Icon::Settings => attribute(
            &mut svg,
            "gear",
            "transform",
            &format!("rotate({} 60 60)", 60. * value),
        ),
        Icon::Close => attribute(
            &mut svg,
            "cross",
            "transform",
            &format!("rotate({} 60 60)", 90. * value),
        ),
        Icon::Usage => attribute(
            &mut svg,
            "needle",
            "transform",
            &format!("rotate({:.2} 60 61.3)", 46. * value),
        ),
        Icon::Sidebar => {
            let x = motion.split_x().to_string();
            attribute(&mut svg, "split", "x1", &x);
            attribute(&mut svg, "split", "x2", &x);
            attribute(
                &mut svg,
                "pane",
                "width",
                &(motion.split_x() - 32.75).max(0.).to_string(),
            );
        }
        Icon::Browser => {
            attribute(
                &mut svg,
                "meridian",
                "rx",
                &format!("{:.3}", motion.meridian_rx()),
            );
            attribute(
                &mut svg,
                "fill",
                "opacity",
                &format!("{:.3}", motion.state.position * 0.3),
            );
            attribute(&mut svg, "live", "opacity", if live { "1" } else { "0" });
        }
        _ => {}
    }
    svg
}

fn attribute(svg: &mut String, class: &str, name: &str, value: &str) {
    // Templates are a checked-in extraction, not user-provided XML.
    let mut start = 0;
    while let Some(at) = svg[start..].find("class=\"") {
        let at = start + at + 7;
        let end = at + svg[at..].find('"').expect("template class");
        if !svg[at..end]
            .split_ascii_whitespace()
            .any(|token| token == class)
        {
            start = end;
            continue;
        }
        let tag_start = svg[..at].rfind('<').expect("template tag");
        let tag_end = end + svg[end..].find('>').expect("template tag end");
        let needle = format!(" {name}=\"");
        if let Some(existing) = svg[tag_start..tag_end].find(&needle) {
            let from = tag_start + existing + needle.len();
            let to = from + svg[from..].find('"').expect("template attribute");
            svg.replace_range(from..to, value);
        } else {
            let insert = if svg.as_bytes()[tag_end - 1] == b'/' {
                tag_end - 1
            } else {
                tag_end
            };
            svg.insert_str(insert, &format!(" {name}=\"{value}\""));
        }
        return;
    }
}

pub fn glass_rim_svg(width: f32, light: bool) -> String {
    let gradient = if light {
        "<linearGradient id=\"rim\" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\"><stop stop-color=\"white\"/><stop offset=\".42\" stop-color=\"#141e3c\" stop-opacity=\".12\"/><stop offset=\".58\" stop-color=\"#141e3c\" stop-opacity=\".12\"/><stop offset=\"1\" stop-color=\"white\"/></linearGradient>"
    } else {
        ""
    };
    let stroke = if light { "url(#rim)" } else { "white" };
    let opacity = if light { 1. } else { 0.16 };
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"180\" viewBox=\"0 0 {width} 30\"><defs>{gradient}</defs><rect x=\".3\" y=\".3\" width=\"{}\" height=\"29.4\" rx=\"14.7\" fill=\"none\" stroke=\"{stroke}\" stroke-opacity=\"{opacity}\" stroke-width=\".6\"/></svg>",
        width * 6.,
        (width - 0.6).max(0.)
    )
}
