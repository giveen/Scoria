//! Isolated visual fixture for the real caption renderer. Linux screenshots do
//! not establish Windows nonclient interactions; those require Windows runtime.
#[path = "../src/assets.rs"]
mod assets;
#[path = "../src/caption.rs"]
mod caption;
#[path = "../src/caption_ui.rs"]
mod caption_ui;
mod size_ui {
    pub fn design(value: f32) -> gpui::Rems {
        gpui::rems(value / 16.)
    }
    pub fn zoom(window: &gpui::Window) -> f32 {
        f32::from(window.rem_size()) / 16.
    }
}
use gpui::{prelude::*, *};
actions!(
    caption_fixture,
    [Smaller, Larger, Dark, Light, Basalt, Quit]
);
struct Fixture {
    zoom: usize,
    theme: &'static str,
    focus: FocusHandle,
}
impl Render for Fixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = [0.8, 1., 1.25, 2.][self.zoom];
        window.set_rem_size(px(16. * zoom));
        let colors = caption::colors(self.theme, true);
        div()
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .flex()
            .pt(size_ui::design(36.))
            .bg(rgb(colors.background))
            .text_color(rgb(colors.symbols))
            .font_family("DejaVu Sans")
            .on_action(cx.listener(|this, _: &Smaller, _, cx| {
                this.zoom = this.zoom.saturating_sub(1);
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Larger, _, cx| {
                this.zoom = (this.zoom + 1).min(3);
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Dark, _, cx| {
                this.theme = "dark";
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Light, _, cx| {
                this.theme = "light";
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Basalt, _, cx| {
                this.theme = "basalt";
                cx.notify()
            }))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .child(
                div()
                    .size_full()
                    .p(size_ui::design(24.))
                    .bg(rgb(if self.theme == "light" {
                        0xffffff
                    } else {
                        0x191919
                    }))
                    .child("Owned caption renderer fixture"),
            )
            .when(
                caption::visible(true, false, false, window.is_fullscreen()),
                |s| s.child(caption_ui::view(self.theme, true, window)),
            )
    }
}
fn main() {
    gpui_platform::application()
        .with_assets(assets::Assets)
        .run(|cx| {
            cx.bind_keys([
                KeyBinding::new("ctrl--", Smaller, None),
                KeyBinding::new("ctrl-=", Larger, None),
                KeyBinding::new("1", Dark, None),
                KeyBinding::new("2", Light, None),
                KeyBinding::new("3", Basalt, None),
                KeyBinding::new("ctrl-q", Quit, None),
            ]);
            cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Scoria GPUI".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        size(px(1280.), px(840.)),
                    ))),
                    ..Default::default()
                },
                |window, cx| {
                    cx.new(|cx| {
                        let focus = cx.focus_handle();
                        window.focus(&focus, cx);
                        Fixture {
                            zoom: 1,
                            theme: "basalt",
                            focus,
                        }
                    })
                },
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
