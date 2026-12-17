//! Native hit areas retain Windows caption commands, drag and snap behavior.
//! No click handler consumes events or bypasses the existing WM_CLOSE policy.
use crate::{caption, size_ui::design};
use gpui::{prelude::*, *};
#[cfg(target_os = "windows")]
#[path = "caption_windows.rs"]
mod native;

pub fn view(choice: &str, system_dark: bool, window: &Window) -> AnyElement {
    let colors = caption::colors(choice, system_dark);
    let control =
        |id: &'static str, area, icon: &'static str, label: &'static str, command: u32| {
            let close = id == "caption-close";
            #[cfg(target_os = "windows")]
            let label = native::label(window, command).unwrap_or_else(|| label.into());
            #[cfg(not(target_os = "windows"))]
            let _ = command;
            div()
                .id(id)
                .group(id)
                .role(Role::Button)
                .aria_label(label)
                .window_control_area(area)
                .h_full()
                .w(design(46.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .text_color(rgb(colors.symbols))
                .on_click(move |event, window, _| {
                    if !event.is_keyboard() {
                        return;
                    }
                    match area {
                        WindowControlArea::Min => window.minimize_window(),
                        WindowControlArea::Max => window.zoom_window(),
                        WindowControlArea::Close => {
                            #[cfg(target_os = "windows")]
                            if let Err(error) = native::request_close(window) {
                                eprintln!("{error}")
                            }
                        }
                        WindowControlArea::Drag => {}
                    }
                })
                .hover(move |style| {
                    if close {
                        style.bg(rgb(0xe81123)).text_color(rgb(0xffffff))
                    } else {
                        style.bg(rgba((colors.foreground << 8) | 26))
                    }
                })
                .child(
                    svg()
                        .path(icon)
                        .size(design(10.))
                        .text_color(rgb(colors.symbols))
                        .group_hover(id, move |style| {
                            if close {
                                style.text_color(rgb(0xffffff))
                            } else {
                                style
                            }
                        }),
                )
        };
    div()
        .id("windows-caption")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .w_full()
        .h(px(caption::overlay_height(crate::size_ui::zoom(window))))
        .flex()
        .items_center()
        .bg(rgb(colors.background))
        .child(
            div()
                .id("caption-drag")
                .window_control_area(WindowControlArea::Drag)
                .flex_1()
                .min_w_0()
                .h_full()
                .pl(design(16.))
                .flex()
                .items_center()
                .gap(design(7.))
                .text_size(design(12.5))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgba((colors.foreground << 8) | 128))
                .child(
                    svg()
                        .path("caption-ghost.svg")
                        .w(design(12.))
                        .h(design(13.))
                        .text_color(rgba((colors.foreground << 8) | 199)),
                )
                .child("Scoria"),
        )
        .child(control(
            "caption-minimize",
            WindowControlArea::Min,
            "caption-minimize.svg",
            "Minimize",
            0xf020,
        ))
        .child(control(
            "caption-maximize",
            WindowControlArea::Max,
            if window.is_maximized() {
                "caption-restore.svg"
            } else {
                "caption-maximize.svg"
            },
            if window.is_maximized() {
                "Restore"
            } else {
                "Maximize"
            },
            if window.is_maximized() {
                0xf120
            } else {
                0xf030
            },
        ))
        .child(control(
            "caption-close",
            WindowControlArea::Close,
            "caption-close.svg",
            "Close",
            0xf060,
        ))
        .into_any_element()
}
