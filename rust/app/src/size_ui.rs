//! Window-specific design lengths. Actual pointer/IME/raster coordinates stay Pixels.
use gpui::*;
use scoria::{
    app_size::{self, Choice, Rect, Room},
    store::Store,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};

pub fn design(value: f32) -> Rems {
    rems(value / 16.)
}
pub fn pixels(value: f32, window: &Window) -> Pixels {
    design(value).to_pixels(window.rem_size())
}
pub fn zoom(window: &Window) -> f32 {
    f32::from(window.rem_size()) / 16.
}
pub fn attach(window: &Window) {
    window
        .observe_window_display(|window, cx| {
            if let Some(state) = cx.try_global::<State>() {
                state.areas.borrow_mut().clear();
            }
            window.refresh();
            cx.refresh_windows();
        })
        .detach();
}

pub struct State {
    choice: Choice,
    store: Store,
    areas: RefCell<HashMap<WindowId, AreaCache>>,
}
struct AreaCache {
    bounds: Bounds<Pixels>,
    scale: f32,
    checked: Instant,
    area: Bounds<Pixels>,
}
impl Global for State {}
pub fn init(profile: std::path::PathBuf, cx: &mut App) {
    let store = Store::new(profile);
    cx.set_global(State {
        choice: Choice::load(&store),
        store,
        areas: Default::default(),
    });
}
pub fn choice(cx: &App) -> Choice {
    cx.try_global::<State>()
        .map_or(Choice::Auto, |state| state.choice)
}
pub fn pick(next: Choice, cx: &mut App) -> anyhow::Result<()> {
    let state = cx.global_mut::<State>();
    next.save(&state.store)?;
    state.choice = next;
    cx.refresh_windows();
    Ok(())
}
fn room(bounds: Bounds<Pixels>) -> Room {
    Room {
        width: f64::from(bounds.size.width),
        height: f64::from(bounds.size.height),
    }
}
pub fn fit(window: &Window, cx: &App) -> f64 {
    app_size::fit(room(area(window, cx)))
}
pub fn area(window: &Window, cx: &App) -> Bounds<Pixels> {
    read_area(window, cx, false)
}
fn read_area(window: &Window, cx: &App, force: bool) -> Bounds<Pixels> {
    let fallback = window
        .display(cx)
        .map(|display| display.visible_bounds())
        .unwrap_or(window.bounds());
    let Some(state) = cx.try_global::<State>() else {
        return fallback;
    };
    let id = window.window_handle().window_id();
    let bounds = window.bounds();
    let scale = window.scale_factor();
    if !force
        && let Some(cached) = state.areas.borrow().get(&id)
        && cached.bounds == bounds
        && cached.scale == scale
        && cached.checked.elapsed() < Duration::from_millis(500)
    {
        return cached.area;
    }
    let area = crate::native_window::work_area(window).unwrap_or(fallback);
    let mut areas = state.areas.borrow_mut();
    if areas.len() > 64 {
        areas.clear();
    }
    areas.insert(
        id,
        AreaCache {
            bounds,
            scale,
            checked: Instant::now(),
            area,
        },
    );
    area
}
pub fn refresh_area(window: &mut Window, cx: &App) {
    let old = cx.try_global::<State>().and_then(|state| {
        state
            .areas
            .borrow()
            .get(&window.window_handle().window_id())
            .map(|cached| cached.area)
    });
    if old != Some(read_area(window, cx, true)) {
        window.refresh();
    }
}
pub fn resolved(window: &Window, cx: &App) -> f32 {
    match choice(cx) {
        Choice::Auto => fit(window, cx) as f32,
        Choice::Manual(value) => value as f32,
    }
}
pub fn initial(cx: &App) -> Bounds<Pixels> {
    let display = cx.primary_display();
    let area = display
        .as_ref()
        .map(|display| display.visible_bounds())
        .unwrap_or(Bounds::new(
            point(px(0.), px(0.)),
            size(px(1920.), px(1080.)),
        ));
    let area = crate::native_window::initial_area(area);
    let (_, opening) = app_size::initial(choice(cx), room(area), 1280., 840.);
    let size = size(px(opening.width as f32), px(opening.height as f32));
    Bounds::new(
        area.center() - point(size.width / 2., size.height / 2.),
        size,
    )
}
#[derive(Default)]
pub struct WindowSize {
    pub zoom: f32,
    minimum: Option<(i32, i32, u32)>,
}
impl WindowSize {
    pub fn sync(&mut self, window: &mut Window, cx: &App, main: bool, split: bool) {
        self.zoom = resolved(window, cx);
        window.set_rem_size(px(16. * self.zoom));
        if !main {
            return;
        }
        let bounds = window.bounds();
        let area = area(window, cx);
        let min = app_size::minimum(f64::from(self.zoom), room(area), split);
        let key = (
            min.width as i32,
            min.height as i32,
            window.scale_factor().to_bits(),
        );
        let rect = |b: Bounds<Pixels>| Rect {
            x: f64::from(b.origin.x),
            y: f64::from(b.origin.y),
            width: f64::from(b.size.width),
            height: f64::from(b.size.height),
        };
        let adjusted = if window.is_maximized() || window.is_fullscreen() {
            None
        } else {
            app_size::adjusted_bounds(rect(bounds), rect(area), min, split)
        };
        if self.minimum != Some(key) || adjusted.is_some() {
            match crate::native_window::size_window(window, min, adjusted) {
                Ok(()) => self.minimum = Some(key),
                Err(error) => {
                    self.minimum = None;
                    log_error(error);
                }
            }
        }
    }
}
fn log_error(error: anyhow::Error) {
    eprintln!("Scoria window size: {error:#}");
}
