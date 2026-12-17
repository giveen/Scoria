//! Miniature windows from the original Appearance HTML/CSS; geometry is in CSS points.
use serde::Serialize;

pub const CHOICES: [&str; 4] = ["basalt", "dark", "light", "system"];

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Colors {
    pub foreground: u32,
    pub ground: u32,
    pub composer: u32,
    pub border: u32,
    pub accent: u32,
    pub contour: u32,
    pub shadow: f32,
}
pub fn colors(theme: &str) -> Option<Colors> {
    Some(match theme {
        "basalt" => Colors {
            foreground: 0xe9ecee,
            ground: 0x151a1f,
            composer: 0x1d242b,
            border: 0x262e36,
            accent: 0xff7a3d,
            contour: 0x262e36,
            shadow: 1.,
        },
        "dark" => Colors {
            foreground: 0xffffff,
            ground: 0x191919,
            composer: 0x1e1e1e,
            border: 0x222222,
            accent: 0xfafafa,
            contour: 0x202020,
            shadow: 1.,
        },
        "light" => Colors {
            foreground: 0,
            ground: 0xffffff,
            composer: 0xffffff,
            border: 0xe2e2e2,
            accent: 0x171717,
            contour: 0xffffff,
            shadow: 0.32,
        },
        _ => return None,
    })
}
pub fn arrow(choice: &str, key: &str) -> Option<&'static str> {
    let step = match key {
        "ArrowRight" | "ArrowDown" => 1,
        "ArrowLeft" | "ArrowUp" => -1,
        _ => return None,
    };
    let index = CHOICES
        .iter()
        .position(|value| *value == choice)
        .map_or(-1, |index| index as i32);
    Some(CHOICES[((index + step + CHOICES.len() as i32) % CHOICES.len() as i32) as usize])
}

fn window(
    theme: &str,
    width: f32,
    height: f32,
    bubble: Option<u32>,
    prefix: &str,
) -> Option<String> {
    let color = colors(theme)?;
    let original = match theme {
        "basalt" => include_str!("../../assets/frame-basalt.svg"),
        "dark" => include_str!("../../assets/frame-dark.svg"),
        "light" => include_str!("../../assets/frame-light.svg"),
        _ => return None,
    };
    let frame = original
        .trim()
        .replace("g0", &format!("{prefix}g0"))
        .replace("g1", &format!("{prefix}g1"))
        .replace("g2", &format!("{prefix}g2"))
        .replacen(
            "<svg ",
            &format!("<svg x=\"0\" y=\"0\" width=\"{width}\" height=\"{height}\" "),
            1,
        );
    let left = width * 0.05;
    let top = width * 0.07;
    let inner_width = width - left;
    let side_width = inner_width * 0.21;
    let side_top = top + inner_width * 0.13;
    let chat_x = left + side_width + inner_width * 0.05;
    let chat_width = width - chat_x;
    let chat_height = height - top;
    let fg = color.foreground;
    let mut svg = frame;
    for (index, fraction) in [1., 0.78, 0.88, 0.64].into_iter().enumerate() {
        let y = side_top + index as f32 * 12.;
        let w = side_width * fraction;
        svg.push_str(&format!(r##"<rect x="{left}" y="{y}" width="{w}" height="5" rx="3" fill="#{fg:06x}" fill-opacity=".14"/>"##));
    }
    let right = width;
    let bottom = height;
    let corner = 8.;
    let start_y = top + corner;
    let start_x = chat_x + corner;
    let ground = color.ground;
    let contour = color.contour;
    svg.push_str(&format!(r##"<path d="M{chat_x},{bottom} V{start_y} Q{chat_x},{top} {start_x},{top} H{right} V{bottom} Z" fill="#{ground:06x}" stroke="#{contour:06x}" stroke-width="1.5"/>"##));
    let bx = chat_x + chat_width * 0.58;
    let by = top + chat_height * 0.12;
    let bw = chat_width * 0.32;
    let bh = chat_height * 0.12;
    let bubble = bubble.unwrap_or(color.accent);
    let bubble_radius = bh.min(bw) * 0.5;
    svg.push_str(&format!(
        r##"<rect x="{bx}" y="{by}" width="{bw}" height="{bh}" rx="{bubble_radius}" fill="#{bubble:06x}"/>"##
    ));
    let gx = chat_x + chat_width * 0.10;
    let gy = top + chat_height * 0.33;
    let size = chat_width * 0.11;
    let accent = color.accent;
    svg.push_str(&include_str!("../../assets/preview-ghost.svg").trim().replacen("<svg ", &format!("<svg x=\"{gx}\" y=\"{gy}\" width=\"{size}\" height=\"{size}\" color=\"#{accent:06x}\" "), 1));
    for (offset, fraction) in [(0., 0.52), (11., 0.34)] {
        let x = chat_x + chat_width * 0.26;
        let y = top + chat_height * 0.36 + offset;
        let w = chat_width * fraction;
        svg.push_str(&format!(r##"<rect x="{x}" y="{y}" width="{w}" height="5" rx="3" fill="#{fg:06x}" fill-opacity=".2"/>"##));
    }
    let x = chat_x + chat_width * 0.09;
    let y = top + chat_height * 0.70;
    let w = chat_width * 0.82;
    let h = chat_height * 0.19;
    let bg = color.composer;
    let edge = color.border;
    let composer_radius = h.min(w) * 0.5;
    let opacity = color.shadow * 0.35;
    svg.push_str(&format!(r##"<defs><filter id="{prefix}shadow" x="-50%" y="-100%" width="200%" height="400%"><feDropShadow dx="0" dy="4" stdDeviation="5" flood-color="#000000" flood-opacity="{opacity}"/></filter></defs><rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{composer_radius}" fill="#{bg:06x}" stroke="#{edge:06x}" stroke-width="1" filter="url(#{prefix}shadow)"/>"##));
    let radius = h * 0.32;
    let cx = x + w - w * 0.04 - radius;
    let cy = y + h * 0.5;
    svg.push_str(&format!(
        r##"<circle cx="{cx}" cy="{cy}" r="{radius}" fill="#{accent:06x}"/>"##
    ));
    Some(svg)
}

pub fn svg(
    choice: &str,
    width: f32,
    scale: f32,
    bubble: Option<u32>,
    mark: Option<(u32, u32, u32)>,
) -> Option<String> {
    if !width.is_finite() || !(20. ..=512.).contains(&width) || !scale.is_finite() || scale <= 0. {
        return None;
    }
    let height = width * 10.5 / 16.;
    let device_width = width * scale.min(8.);
    let device_height = height * scale.min(8.);
    let mut body = if choice == "system" {
        let light = window("light", width, height, bubble, "a")?;
        let dark = window("dark", width, height, bubble, "b")?;
        format!(
            r##"<defs><clipPath id="diagonal"><polygon points="{width},0 {width},{height} 0,{height}"/></clipPath></defs>{light}<g clip-path="url(#diagonal)">{dark}</g>"##
        )
    } else {
        window(choice, width, height, bubble, "a")?
    };
    if let Some((ground, accent, ink)) = mark {
        body.push_str(&format!(r##"<circle cx="17" cy="17" r="12" fill="#{ground:06x}"/><circle cx="17" cy="17" r="10" fill="#{accent:06x}"/><g transform="translate(11.5 11.5) scale(.9166667)"><path d="M2.6 6.3l2.3 2.3 4.6-4.9" fill="none" stroke="#{ink:06x}" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"/></g>"##));
    }
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{device_width}" height="{device_height}" viewBox="0 0 {width} {height}" preserveAspectRatio="none">{body}</svg>"##
    ))
}
