//! Public-GPUI adapter for the Source scrollbar; all dynamics live in the core.
use gpui::*;
use scoria::scrollbar::{PageMotion, Scrollbar, Transition};
use std::{cell::Cell, time::Instant};

pub(super) struct SettingsScroll {
    pub(super) handle: ScrollHandle,
    pub(super) color: Cell<u32>,
    pub(super) background: Cell<u32>,
    pub(super) alpha: Cell<(f32, f32)>,
    model: Scrollbar,
    clock: Instant,
    track: Bounds<Pixels>,
    hover: bool,
    scheduled: bool,
    animating: bool,
    page: Option<PageMotion>,
    chrome: Transition,
    track_opacity: Transition,
    fade_top: Transition,
    fade_bottom: Transition,
    selected: String,
    subscriptions: Vec<Subscription>,
}
impl SettingsScroll {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            handle: ScrollHandle::new(),
            color: Cell::new(0xffffff),
            background: Cell::new(0x161b22),
            alpha: Cell::new((0.38, 0.65)),
            model: Scrollbar::new(false, 0.),
            clock: Instant::now(),
            track: Bounds::default(),
            hover: false,
            scheduled: false,
            animating: false,
            page: None,
            chrome: Transition::new(0., 200.),
            track_opacity: Transition::new(0., 200.),
            fade_top: Transition::new(0., 300.),
            fade_bottom: Transition::new(0., 300.),
            selected: String::new(),
            subscriptions: Vec::new(),
        };
        this.subscriptions
            .push(cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.cancel(cx);
                }
            }));
        this.subscriptions
            .push(cx.observe_window_visibility(window, |this, _, window, cx| {
                if !window.is_visible() {
                    this.cancel(cx);
                }
            }));
        this
    }
    fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64() * 1000.
    }
    pub(super) fn select(&mut self, page: &str) {
        if self.selected != page {
            self.reset();
            self.selected = page.to_owned();
        }
    }
    pub(super) fn reset(&self) {
        self.handle.set_offset(point(px(0.), px(0.)));
    }
    fn scroll(&self, zoom: f64) -> f64 {
        -f64::from(self.handle.offset().y) / zoom
    }
    fn set_scroll(&self, value: f64, zoom: f64) {
        let max = f64::from(self.handle.max_offset().y) / zoom;
        self.handle.set_offset(point(
            self.handle.offset().x,
            px((-value.clamp(0., max.max(0.)) * zoom) as f32),
        ));
    }
    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        self.model.pointer_up(self.now());
        self.chrome.set(f64::from(self.hover), self.now());
        self.page = None;
        cx.notify();
    }
    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.scheduled {
            return;
        }
        self.scheduled = true;
        cx.on_next_frame(window, |this, window, cx| {
            this.scheduled = false;
            let now = this.now();
            let reduced = cx.reduce_motion();
            this.model.expire(now);
            this.animating = this.model.tick(now, reduced);
            // Source explicitly requests smooth paging even under reduced
            // motion; only its size/edge dynamics opt out.
            let page = this
                .page
                .as_mut()
                .map(|page| (page.advance(now), page.finished(now)));
            if let Some((position, finished)) = page {
                this.set_scroll(position, crate::size_ui::zoom(window) as f64);
                if finished {
                    this.page = None;
                }
            }
            cx.notify();
            if this.animating || this.page.is_some() || this.transitions_moving(now) {
                this.schedule(window, cx);
            }
        });
    }
    fn refresh(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.track = bounds;
        let zoom = crate::size_ui::zoom(window) as f64;
        let viewport = f64::from(self.handle.bounds().size.height) / zoom;
        let content = viewport + f64::from(self.handle.max_offset().y) / zoom;
        let now = self.now();
        let scroll = self.scroll(zoom);
        self.model.update(
            viewport,
            content,
            f64::from(bounds.size.height) / zoom,
            scroll,
        );
        self.model.on_scroll(scroll, now, cx.reduce_motion());
        self.track_opacity.set(f64::from(self.model.visible), now);
        if !self.model.visible {
            self.hover = false;
            self.chrome.set(0., now);
        }
        self.fade_top.set(f64::from(scroll > 1.), now);
        self.fade_bottom
            .set(f64::from(scroll + viewport < content - 1.), now);
        if self.model.animation_pending(now) {
            if !self.animating {
                self.model.wake(now);
                self.animating = true;
            }
            self.schedule(window, cx);
        }
        if self.transitions_moving(now) {
            self.schedule(window, cx);
        }
    }
    fn transitions_moving(&self, now: f64) -> bool {
        self.chrome.moving(now)
            || self.track_opacity.moving(now)
            || self.fade_top.moving(now)
            || self.fade_bottom.moving(now)
    }
    pub(super) fn wheel(
        &mut self,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page = None;
        let zoom = crate::size_ui::zoom(window) as f64;
        self.model
            .on_scroll(self.scroll(zoom), self.now(), cx.reduce_motion());
        // GPUI offsets grow toward the top; DOM deltaY grows toward the bottom.
        let (delta, mode) = match event.delta {
            ScrollDelta::Pixels(point) => (-f64::from(point.y) / zoom, 0),
            ScrollDelta::Lines(point) => (-f64::from(point.y), 1),
        };
        let now = self.now();
        self.model.on_wheel(delta, mode, now, cx.reduce_motion());
        if !self.animating {
            self.model.wake(now);
            self.animating = true;
        }
        self.schedule(window, cx);
        cx.notify();
    }
    fn down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.button != MouseButton::Left || !self.model.visible {
            return;
        }
        let zoom = crate::size_ui::zoom(window) as f64;
        let now = self.now();
        let (top, height) = self.model.geometry(now).unwrap();
        let width = 4. + 2. * self.chrome.value(now);
        let x = f64::from(event.position.x - self.track.left()) / zoom;
        let y = f64::from(event.position.y - self.track.top()) / zoom;
        let track_width = f64::from(self.track.size.width) / zoom;
        let thumb = y >= top
            && y <= top + height
            && x >= (track_width - width) / 2.
            && x <= (track_width + width) / 2.;
        if let Some(delta) = self.model.pointer_down(y, 0., thumb, true, now) {
            let from = self.scroll(zoom);
            let max = f64::from(self.handle.max_offset().y) / zoom;
            let to = (from + delta).clamp(0., max.max(0.));
            self.page = Some(PageMotion::new(from, to));
            self.schedule(window, cx);
        }
        self.chrome
            .set(f64::from(self.hover || self.model.drag.is_some()), now);
        if self.transitions_moving(now) {
            self.schedule(window, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
    fn movement(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.cancel(cx);
            return;
        }
        let zoom = crate::size_ui::zoom(window) as f64;
        if let Some(to) = self
            .model
            .pointer_move(f64::from(event.position.y - self.track.top()) / zoom)
        {
            self.page = None;
            self.set_scroll(to, zoom);
            window.prevent_default();
            cx.stop_propagation();
            cx.notify();
        }
    }
}
impl Render for SettingsScroll {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.entity().downgrade();
        let draw = weak.clone();
        div()
            .id("settings-source-scrollbar")
            .absolute()
            .top(super::design(20.))
            .bottom(super::design(20.))
            .right(super::design(10.))
            .w(super::design(12.))
            .on_hover(cx.listener(|this, hovered, window, cx| {
                this.hover = *hovered && this.model.visible;
                let now = this.now();
                this.chrome
                    .set(f64::from(this.hover || this.model.drag.is_some()), now);
                this.schedule(window, cx);
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| this.down(event, window, cx)),
            )
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let _ = weak.update(cx, |this, cx| this.refresh(bounds, window, cx));
                    },
                    move |_, _, window, cx| {
                        let _ = draw.update(cx, |this, cx| {
                            let zoom = crate::size_ui::zoom(window);
                            let page = this.handle.bounds();
                            let now = this.now();
                            for (top, opacity) in [
                                (true, this.fade_top.value(now)),
                                (false, this.fade_bottom.value(now)),
                            ] {
                                if opacity <= 0. {
                                    continue;
                                }
                                let height = px(28. * zoom).min(page.size.height);
                                let bounds = Bounds::new(
                                    point(
                                        page.left(),
                                        if top {
                                            page.top()
                                        } else {
                                            page.bottom() - height
                                        },
                                    ),
                                    size(page.size.width, height),
                                );
                                let clear = rgb(this.background.get()).opacity(0.);
                                let solid = rgb(this.background.get()).opacity(opacity as f32);
                                let gradient = if top {
                                    linear_gradient(
                                        180.,
                                        linear_color_stop(solid, 0.),
                                        linear_color_stop(clear, 0.7),
                                    )
                                } else {
                                    linear_gradient(
                                        180.,
                                        linear_color_stop(clear, 0.),
                                        linear_color_stop(solid, 0.7),
                                    )
                                };
                                let radius = px(12. * zoom);
                                window.paint_quad(fill(bounds, gradient).corner_radii(Corners {
                                    top_left: if top { radius } else { px(0.) },
                                    top_right: if top { radius } else { px(0.) },
                                    bottom_left: if top { px(0.) } else { radius },
                                    bottom_right: if top { px(0.) } else { radius },
                                }));
                            }
                            let track_opacity = this.track_opacity.value(now) as f32;
                            if track_opacity > 0. {
                                let (top, height) = this.model.geometry(this.now()).unwrap();
                                let intensity = this.chrome.value(now) as f32;
                                let width = 4. + 2. * intensity;
                                let bounds = Bounds::new(
                                    point(
                                        this.track.center().x - px(width * zoom / 2.),
                                        this.track.top() + px(top as f32 * zoom),
                                    ),
                                    size(px(width * zoom), px(height as f32 * zoom)),
                                );
                                window.paint_quad(
                                    fill(
                                        bounds,
                                        rgb(this.color.get()).opacity({
                                            let (idle, hover) = this.alpha.get();
                                            (idle + (hover - idle) * intensity) * track_opacity
                                        }),
                                    )
                                    .corner_radii(px(3. * zoom)),
                                );
                            }
                            let moving = cx.entity().downgrade();
                            window.on_mouse_event(
                                move |event: &MouseMoveEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Bubble {
                                        let _ = moving.update(cx, |this, cx| {
                                            this.movement(event, window, cx)
                                        });
                                    }
                                },
                            );
                            let release = cx.entity().downgrade();
                            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                                if phase == DispatchPhase::Bubble
                                    && event.button == MouseButton::Left
                                {
                                    let _ = release.update(cx, |this, cx| {
                                        if this.model.drag.is_some() {
                                            this.model.pointer_up(this.now());
                                            this.chrome.set(f64::from(this.hover), this.now());
                                            cx.notify();
                                        }
                                    });
                                }
                            });
                        });
                    },
                )
                .size_full(),
            )
    }
}
