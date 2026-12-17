use gpui::{prelude::*, *};
use std::time::{Duration, Instant};
struct Probe {
    stage: usize,
    changed: Instant,
    checked_gpu: bool,
}
impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.checked_gpu {
            let specs = window
                .gpu_specs()
                .expect("owned runtime needs renderer specs");
            assert!(
                specs.is_software_emulated,
                "owned fixture must use a software adapter"
            );
            eprintln!("SCORIA_SOFTWARE_GPU {specs:?}");
            self.checked_gpu = true;
            assert!(
                window
                    .set_resize_constraints(Some(size(px(f32::NAN), px(1.))), None)
                    .is_err()
            );
            assert!(
                window
                    .set_resize_constraints(Some(size(px(1_000_000.), px(1_000_000.))), None)
                    .is_err()
            );
            eprintln!("SCORIA_INVALID_CONSTRAINTS_REJECTED");
        }
        if self.changed.elapsed() > Duration::from_millis(600) {
            const LIMITS: [(f32, f32); 5] = [
                (400., 432.),
                (500., 540.),
                (625., 675.),
                (1000., 1080.),
                (2000., 1080.),
            ];
            if let Some(&(width, height)) = LIMITS.get(self.stage) {
                let minimum = size(px(width), px(height));
                match window.set_resize_constraints(
                    Some(minimum),
                    if self.stage == 4 { None } else { Some(minimum) },
                ) {
                    Ok(()) => {
                        eprintln!(
                            "SCORIA_CONSTRAINT_STAGE {} {} {}",
                            self.stage, width, height
                        );
                        window.resize(minimum)
                    }
                    Err(error) => {
                        eprintln!("SCORIA_CONSTRAINT_ERROR {error}");
                        cx.quit()
                    }
                }
                self.stage += 1;
                self.changed = Instant::now();
            } else {
                eprintln!("SCORIA_CONSTRAINT_DONE");
                cx.quit()
            }
        }
        window.request_animation_frame();
        div()
            .size_full()
            .bg(rgb(0x151a1f))
            .text_color(rgb(0xd6d9db))
            .child(format!("Owned Wayland constraints stage{}", self.stage))
    }
}
fn main() {
    Application::with_platform(gpui_platform_linux::current_platform(false)).run(|cx| {
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Owned Wayland constraint probe".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(800.), px(700.)),
                ))),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| Probe {
                    stage: 0,
                    changed: Instant::now(),
                    checked_gpu: false,
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
