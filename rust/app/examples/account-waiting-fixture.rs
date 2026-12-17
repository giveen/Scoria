//! Real shared component with owned frame counts, no provider/account service.
use gpui::{prelude::*, *};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};
actions!(account_waiting_fixture, [Hide, Motion, Quit]);
struct Fixture {
    show: bool,
    reduced: bool,
    focus: FocusHandle,
    store: scoria::store::Store,
    frames: Arc<AtomicUsize>,
    checked_gpu: bool,
}
impl Render for Fixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.checked_gpu {
            assert!(
                window
                    .gpu_specs()
                    .expect("fixture renderer missing")
                    .is_software_emulated,
                "fixture requires software rendering"
            );
            self.checked_gpu = true;
        }
        let store = self.store.clone();
        let frames = self.frames.clone();
        let show = self.show;
        let reduced = cx.reduce_motion();
        let colors = scoria::waiting_text::colors("basalt", true);
        div()
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .gap(px(20.))
            .p(px(64.))
            .bg(rgb(0x151a1f))
            .text_color(rgb(0xd6d9db))
            .font_family("Noto Sans")
            .on_action(cx.listener(|this, _: &Hide, _, cx| {
                this.show = !this.show;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Motion, _, cx| {
                this.reduced = !this.reduced;
                cx.set_reduce_motion(this.reduced);
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &Quit, _, cx| cx.quit()))
            .child(
                "Owned account animation fixture: H toggles visibility, M toggles reduced motion",
            )
            .when(self.show, |element| {
                element
                    .child(scoria::waiting_text::waiting(
                        "fixture-antigravity",
                        "Checking Antigravity CLI…",
                        colors.foreground,
                        cx.reduce_motion(),
                    ))
                    .child(scoria::waiting_text::waiting(
                        "fixture-copilot",
                        "Checking Copilot CLI…",
                        colors.foreground,
                        cx.reduce_motion(),
                    ))
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, _, _| {
                        let frame = frames.fetch_add(1, Ordering::AcqRel) + 1;
                        store
                            .write(
                                "wave-frames",
                                &serde_json::json!({"frames":frame,"show":show,"reduced":reduced}),
                            )
                            .expect("owned fixture frame record failed");
                    },
                )
                .size(px(1.)),
            )
    }
}
fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    let profile = PathBuf::from(
        args.windows(2)
            .find(|pair| pair[0] == "--profile")
            .expect("owned --profile required")[1]
            .clone(),
    );
    let root = PathBuf::from(
        std::env::var_os("SCORIA_OWNED_CLI_ROOT").expect("owned capture root required"),
    );
    assert!(
        profile
            .canonicalize()
            .unwrap()
            .starts_with(root.canonicalize().unwrap())
    );
    let store = scoria::store::Store::new(profile.join("store"));
    gpui_platform::application().run(move |cx| {
        cx.set_reduce_motion(false);
        cx.bind_keys([
            KeyBinding::new("h", Hide, None),
            KeyBinding::new("m", Motion, None),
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
            move |window, cx| {
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    Fixture {
                        show: true,
                        reduced: false,
                        focus,
                        store,
                        frames: Arc::new(AtomicUsize::new(0)),
                        checked_gpu: false,
                    }
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
