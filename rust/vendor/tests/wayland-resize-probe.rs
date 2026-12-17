use gpui::{prelude::*, *};
actions!(
    resize_probe,
    [
        One, Two, Three, Four, Five, Six, Seven, Maximize, Fullscreen, Quit
    ]
);
struct Probe {
    stage: usize,
    installed: Option<usize>,
    last: Size<Pixels>,
    focus: FocusHandle,
    created: std::time::Instant,
    inset: f32,
    mode: (bool, bool),
}
impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.installed != Some(self.stage)
            && self.created.elapsed() > std::time::Duration::from_millis(750)
        {
            let specs = window
                .gpu_specs()
                .expect("owned resize proof needs renderer specs");
            assert!(specs.is_software_emulated);
            let (width, height, fixed) = [
                (400., 432., false),
                (500., 540., false),
                (625., 675., false),
                (1000., 1080., false),
                (380., 540., true),
                (480., 620., true),
                (380., 540., true),
            ][self.stage];
            let minimum = size(px(width), px(height));
            window
                .set_resize_constraints(Some(minimum), fixed.then_some(minimum))
                .unwrap();
            window.resize(size(
                minimum.width + px(200. + 2. * self.inset),
                minimum.height + px(150. + 2. * self.inset),
            ));
            self.installed = Some(self.stage);
            eprintln!(
                "SCORIA_INTERACTIVE_STAGE {} {} {}",
                self.stage,
                f32::from(minimum.width),
                f32::from(minimum.height)
            );
            eprintln!(
                "SCORIA_INTERACTIVE_DEVICE {} INSET {}",
                window.scale_factor(),
                self.inset
            );
        }
        let viewport = window.viewport_size();
        let current = if window.is_fullscreen() || window.is_maximized() {
            viewport
        } else {
            size(
                viewport.width - px(2. * self.inset),
                viewport.height - px(2. * self.inset),
            )
        };
        let mode = (window.is_maximized(), window.is_fullscreen());
        if self.last != current || self.mode != mode {
            eprintln!(
                "SCORIA_INTERACTIVE_SIZE {} {} {}",
                self.stage,
                f32::from(current.width),
                f32::from(current.height)
            );
            eprintln!(
                "SCORIA_INTERACTIVE_MODE {} {} {} {}",
                mode.0 as u8,
                mode.1 as u8,
                f32::from(viewport.width),
                f32::from(viewport.height)
            );
            self.last = current;
            self.mode = mode;
        }
        window.request_animation_frame();
        div()
            .track_focus(&self.focus)
            .size_full()
            .relative()
            .bg(rgb(0x101114))
            .text_color(rgb(0xffffff))
            .on_action(cx.listener(|this, _: &One, _, cx| {
                this.stage = 0;
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Two, _, cx| {
                this.stage = 1;
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Three, _, cx| {
                this.stage = 2;
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Four, _, cx| {
                this.stage = 3;
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Five, _, cx| {
                this.stage = 4;
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Six, _, cx| {
                this.stage = 5;
                cx.notify()
            }))
            .on_action(cx.listener(|this, _: &Seven, _, cx| {
                this.stage = 6;
                cx.notify()
            }))
            .on_action(cx.listener(|_, _: &Maximize, window, _| window.zoom_window()))
            .on_action(cx.listener(|_, _: &Fullscreen, window, _| window.toggle_fullscreen()))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .child(
                div()
                    .absolute()
                    .inset(px(self.inset))
                    .bg(rgb(0x204060))
                    .child("Owned public Wayland resize proof"),
            )
            .child(
                div()
                    .id("owned-resize-grip")
                    .absolute()
                    .bottom(px(self.inset))
                    .right(px(self.inset))
                    .size(px(20.))
                    .bg(rgb(0xff3401))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.start_window_resize(ResizeEdge::BottomRight);
                        cx.stop_propagation()
                    }),
            )
    }
}
fn main() {
    Application::with_platform(gpui_platform_linux::current_platform(false)).run(|cx| {
        cx.bind_keys([
            KeyBinding::new("1", One, None),
            KeyBinding::new("2", Two, None),
            KeyBinding::new("3", Three, None),
            KeyBinding::new("4", Four, None),
            KeyBinding::new("5", Five, None),
            KeyBinding::new("6", Six, None),
            KeyBinding::new("7", Seven, None),
            KeyBinding::new("m", Maximize, None),
            KeyBinding::new("f", Fullscreen, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Owned Wayland interactive resize".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(800.), px(700.)),
                ))),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    let inset = std::env::var("SCORIA_RESIZE_INSET")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0.);
                    window.set_client_inset(px(inset));
                    Probe {
                        stage: 0,
                        installed: None,
                        last: size(px(0.), px(0.)),
                        focus,
                        created: std::time::Instant::now(),
                        inset,
                        mode: (false, false),
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
