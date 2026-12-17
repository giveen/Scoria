//! Native text-mask rendition of the original account `compact-wave` background.
use gpui::*;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

pub const DURATION_MS: u64 = 1900;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub foreground: u32,
    pub success: u32,
    pub danger: u32,
}
pub fn colors(theme: &str, system_dark: bool) -> Colors {
    match theme {
        "light" => Colors {
            foreground: 0,
            success: 0x168a46,
            danger: 0xd63028,
        },
        "system" if !system_dark => colors("light", false),
        "dark" | "system" => Colors {
            foreground: 0xffffff,
            success: 0x6ecd8c,
            danger: 0xff7369,
        },
        _ => Colors {
            foreground: 0xe9ecee,
            success: 0xa3b84b,
            danger: 0xd93a5b,
        },
    }
}
/// CSS cubic-bezier(.45,.05,.55,.95): solve x first, then evaluate y.
pub fn eased(progress: f64) -> f64 {
    let progress = if progress.is_finite() {
        progress.clamp(0., 1.)
    } else {
        0.
    };
    let bezier = |t: f64, a: f64, b: f64| {
        3. * (1. - t).powi(2) * t * a + 3. * (1. - t) * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..40 {
        let mid = (lo + hi) * 0.5;
        if bezier(mid, 0.45, 0.55) < progress {
            lo = mid
        } else {
            hi = mid
        }
    }
    bezier((lo + hi) * 0.5, 0.05, 0.95)
}
pub fn position(progress: f64) -> f64 {
    1. - eased(progress)
}
/// Pixel-center position inside a 250%-wide background, moving 100% -> 0%.
pub fn alpha(x: f64, progress: f64) -> f32 {
    let x = if x.is_finite() { x.clamp(0., 1.) } else { 0. };
    let u = (x + 1.5 * position(progress)) / 2.5;
    if u <= 0.34 || u >= 0.66 {
        0.58
    } else if u <= 0.5 {
        (0.58 + (0.14 - 0.58) * (u - 0.34) / 0.16) as f32
    } else {
        (0.14 + (0.58 - 0.14) * (u - 0.5) / 0.16) as f32
    }
}
fn shaped(text: SharedString, font: Font, font_size: Pixels, window: &Window) -> ShapedLine {
    window.text_system().shape_line(
        text.clone(),
        font_size,
        &[TextRun {
            len: text.len(),
            font,
            color: white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        }],
        None,
    )
}
fn fit(
    text: SharedString,
    font: Font,
    font_size: Pixels,
    width: Pixels,
    window: &Window,
) -> ShapedLine {
    let line = shaped(text.clone(), font.clone(), font_size, window);
    if line.width <= width {
        return line;
    }
    let ends = text
        .grapheme_indices(true)
        .map(|(offset, _)| offset)
        .chain(std::iter::once(text.len()))
        .collect::<Vec<_>>();
    let (mut lo, mut hi) = (0, ends.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate = format!("{}…", &text[..ends[mid]]);
        if shaped(candidate.into(), font.clone(), font_size, window).width <= width {
            lo = mid
        } else {
            hi = mid - 1
        }
    }
    shaped(
        format!("{}…", &text[..ends[lo]]).into(),
        font,
        font_size,
        window,
    )
}
fn ink(text: SharedString, color: u32, phase: f32) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let scale = f32::from(window.rem_size()) / 16.;
            let line = fit(
                text,
                window.text_style().font(),
                px(13. * scale),
                bounds.size.width,
                window,
            );
            (line, px(18. * scale))
        },
        move |bounds, (line, height), window, cx| {
            let device_scale = window.scale_factor();
            let baseline =
                bounds.origin.y + (height - line.ascent - line.descent) / 2. + line.ascent;
            let width = f64::from(f32::from(bounds.size.width));
            if width <= 0. || !device_scale.is_finite() || device_scale <= 0. {
                return;
            }
            let result = window.with_content_mask(Some(ContentMask { bounds }), |window| {
                window.paint_layer(|window| -> anyhow::Result<()> {
                    for run in &line.runs {
                        // Font-wide ink bounds include combining marks/overhangs; do not
                        // limit strips to the glyph advance and accidentally cut accents.
                        let glyph_bounds = window
                            .text_system()
                            .bounding_box(run.font_id, line.font_size);
                        for glyph in run.glyphs.iter() {
                            let origin = point(
                                bounds.origin.x + glyph.position.x,
                                baseline + glyph.position.y,
                            );
                            if glyph.is_emoji {
                                window.paint_emoji(
                                    origin,
                                    run.font_id,
                                    glyph.id,
                                    line.font_size,
                                )?;
                                continue;
                            }
                            let left = f32::from(origin.x + glyph_bounds.origin.x)
                                .max(f32::from(bounds.left()));
                            let right = f32::from(
                                origin.x + glyph_bounds.origin.x + glyph_bounds.size.width,
                            )
                            .min(f32::from(bounds.right()));
                            for pixel in (left * device_scale).floor() as i32
                                ..(right * device_scale).ceil() as i32
                            {
                                let x = (pixel as f32) / device_scale;
                                let normalized = (f64::from(x + 0.5 / device_scale)
                                    - f64::from(f32::from(bounds.left())))
                                    / width;
                                let mut tint: Hsla = rgb(color).into();
                                tint.a = alpha(normalized, f64::from(phase));
                                let clip = Bounds::new(
                                    point(px(x), bounds.top()),
                                    size(px(1. / device_scale), bounds.size.height),
                                );
                                window.with_content_mask(
                                    Some(ContentMask { bounds: clip }),
                                    |window| {
                                        window.paint_glyph(
                                            origin,
                                            run.font_id,
                                            glyph.id,
                                            line.font_size,
                                            tint,
                                        )
                                    },
                                )?;
                            }
                        }
                    }
                    Ok(())
                })
            });
            if let Err(error) = result {
                eprintln!("Account waiting text could not be drawn: {error:#}");
            }
            let _ = cx;
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .w_full()
    .h_full()
}
/// No task or global timer is created: AnimationExt schedules only the live
/// element's frames, and stops when it is removed or reduced motion is enabled.
pub fn waiting(
    id: &'static str,
    text: impl Into<SharedString>,
    color: u32,
    reduced_motion: bool,
) -> AnyElement {
    let text = text.into();
    let label = div()
        .id(id)
        .role(Role::Status)
        .aria_label(text.clone())
        .relative()
        .max_w(rems(220. / 16.))
        .flex_shrink_0()
        .overflow_hidden()
        .text_size(rems(13. / 16.))
        .line_height(rems(18. / 16.))
        .font_weight(FontWeight::NORMAL)
        .child(div().invisible().whitespace_nowrap().child(text.clone()));
    if reduced_motion {
        label.child(ink(text, color, 0.)).into_any_element()
    } else {
        label
            .with_animation(
                SharedString::from(format!("{id}-wave")),
                Animation::new(Duration::from_millis(DURATION_MS)).repeat(),
                move |element, phase| element.child(ink(text.clone(), color, phase)),
            )
            .into_any_element()
    }
}
