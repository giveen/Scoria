//! Source scrollbar dynamics in design points and monotonic milliseconds.
//!
//! Geometry is independent of GPUI so the unchanged JavaScript implementation
//! can serve as a differential oracle. The caller owns timers and redraws.

const PAD: f64 = 2.;
const MIN_THUMB: f64 = 24.;
const MAX_SQUISH: f64 = 0.25;
const SQUISH_DURATION: f64 = 280.;

pub fn cubic_bezier(x: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    if x <= 0. {
        return 0.;
    }
    if x >= 1. {
        return 1.;
    }
    let t = bezier_parameter(x, x1, x2);
    3. * y1 * (1. - t).powi(2) * t + 3. * y2 * (1. - t) * t * t + t * t * t
}
fn bezier_parameter(x: f64, x1: f64, x2: f64) -> f64 {
    let mut low = 0_f64;
    let mut high = 1_f64;
    for _ in 0..32 {
        let t = (low + high) / 2.;
        let curve_x = 3. * x1 * (1. - t).powi(2) * t + 3. * x2 * (1. - t) * t * t + t * t * t;
        if curve_x < x {
            low = t;
        } else {
            high = t;
        }
    }
    (low + high) / 2.
}

/// Desktop Chromium programmatic scroll defaults, independently characterized
/// by the actual Electron fixture. Caller owns the first presented-frame epoch.
pub fn page_duration(distance: f64) -> f64 {
    (distance.abs().sqrt() * 1000. / 60.).min(1500.)
}
pub fn page_progress(elapsed: f64, distance: f64) -> f64 {
    let duration = page_duration(distance);
    if duration == 0. {
        1.
    } else {
        cubic_bezier(elapsed / duration, 0.4, 0., 0., 1.)
    }
}

/// One fresh CSSOM smooth-scroll request, starting at its first presented frame.
#[derive(Clone, Copy, Debug)]
pub struct PageMotion {
    from: f64,
    to: f64,
    start: Option<f64>,
    duration: f64,
}
impl PageMotion {
    pub fn new(from: f64, to: f64) -> Self {
        Self {
            from,
            to,
            start: None,
            duration: page_duration(to - from),
        }
    }
    pub fn value(self, now: f64) -> f64 {
        if self.duration == 0. {
            return self.to;
        }
        let Some(start) = self.start else {
            return self.from;
        };
        self.from
            + (self.to - self.from) * cubic_bezier((now - start) / self.duration, 0.4, 0., 0., 1.)
    }
    pub fn advance(&mut self, now: f64) -> f64 {
        self.start.get_or_insert(now);
        self.value(now)
    }
    pub fn finished(self, now: f64) -> bool {
        self.duration == 0. || self.start.is_some_and(|start| now - start >= self.duration)
    }
}

/// CSS `ease` (cubic-bezier(.25,.1,.25,1)), including interrupted transitions.
#[derive(Clone, Copy, Debug)]
pub struct Transition {
    from: f64,
    to: f64,
    start: f64,
    duration: f64,
    full_duration: f64,
    reversing_start: f64,
    shortening: f64,
}
impl Transition {
    pub fn new(value: f64, duration: f64) -> Self {
        Self {
            from: value,
            to: value,
            start: f64::NEG_INFINITY,
            duration,
            full_duration: duration,
            reversing_start: value,
            shortening: 1.,
        }
    }
    pub fn set(&mut self, value: f64, now: f64) {
        if self.to != value {
            let current = self.value(now);
            if self.moving(now) && value == self.reversing_start {
                let progress =
                    cubic_bezier((now - self.start) / self.duration, 0.25, 0.1, 0.25, 1.);
                self.shortening = (progress * self.shortening + 1. - self.shortening)
                    .abs()
                    .clamp(0., 1.);
                self.duration = self.full_duration * self.shortening;
                self.reversing_start = self.to;
            } else {
                self.duration = self.full_duration;
                self.shortening = 1.;
                self.reversing_start = current;
            }
            self.from = current;
            self.to = value;
            self.start = now;
        }
    }
    pub fn value(self, now: f64) -> f64 {
        if self.duration == 0. {
            return self.to;
        }
        let x = ((now - self.start) / self.duration).clamp(0., 1.);
        if x >= 1. {
            return self.to;
        }
        if x <= 0. {
            return self.from;
        }
        let curve_y = cubic_bezier(x, 0.25, 0.1, 0.25, 1.);
        self.from + (self.to - self.from) * curve_y
    }
    pub fn moving(self, now: f64) -> bool {
        self.from != self.to && now - self.start < self.duration
    }
    pub fn active_duration(self) -> f64 {
        self.duration
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub height: f64,
    pub track_height: f64,
    pub max: f64,
    pub ratio: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Edge {
    pub wheel: f64,
    pub force: f64,
    pub start: f64,
    pub amplitude: f64,
}
impl Default for Edge {
    fn default() -> Self {
        Self {
            wheel: f64::NEG_INFINITY,
            force: 0.,
            start: f64::NEG_INFINITY,
            amplitude: 0.,
        }
    }
}
impl Edge {
    fn squish(self, now: f64) -> f64 {
        let u = (now - self.start) / SQUISH_DURATION;
        if u > 0. && u < 1. {
            self.amplitude * (std::f64::consts::PI * u).sin().powi(2)
        } else {
            0.
        }
    }
    fn bump(&mut self, now: f64, fresh: bool, reduced_motion: bool) {
        if reduced_motion {
            return;
        }
        let q = self.squish(now);
        let amplitude = MAX_SQUISH * (1. - (-self.force / 40.).exp());
        let rising = now - self.start < SQUISH_DURATION / 2.;
        if !fresh && !(rising && amplitude > self.amplitude) {
            return;
        }
        self.amplitude = q.max(amplitude);
        if self.amplitude == 0. {
            return;
        }
        self.start =
            now - SQUISH_DURATION * (q / self.amplitude).sqrt().asin() / std::f64::consts::PI;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub y: f64,
    pub scroll: f64,
}

#[derive(Clone, Debug)]
pub struct Scrollbar {
    pub target: Option<Target>,
    pub size: [f64; 2],
    pub visible: bool,
    pub drag: Option<Drag>,
    pub top: Edge,
    pub bottom: Edge,
    pub scroll_top: f64,
    pub viewport_height: f64,
    pub content_height: f64,
    pub auto_hide: bool,
    pub active: bool,
    hide_at: Option<f64>,
    last: f64,
}
impl Scrollbar {
    pub fn new(auto_hide: bool, scroll_top: f64) -> Self {
        Self {
            target: None,
            size: [0., 0.],
            visible: false,
            drag: None,
            top: Edge::default(),
            bottom: Edge::default(),
            scroll_top,
            viewport_height: 0.,
            content_height: 0.,
            auto_hide,
            active: false,
            hide_at: None,
            last: 0.,
        }
    }
    pub fn update(&mut self, viewport: f64, content: f64, track: f64, scroll: f64) {
        self.viewport_height = viewport;
        self.content_height = content;
        let max = content - viewport;
        let visible = max > 1.;
        let track_height = track - 2. * PAD;
        let height = if visible {
            MIN_THUMB.max(track_height * viewport / content)
        } else {
            track_height
        };
        let ratio = if visible {
            (scroll / max).clamp(0., 1.)
        } else {
            self.target.map_or(0., |target| target.ratio)
        };
        self.target = Some(Target {
            height,
            track_height,
            max,
            ratio,
        });
        if visible && !self.visible {
            self.size = [height, 0.];
        }
        self.visible = visible;
        if !visible {
            self.hide();
        }
    }
    pub fn activity(&mut self, now: f64) {
        if !self.auto_hide || !self.visible {
            return;
        }
        self.active = true;
        self.hide_at = if self.drag.is_none() {
            Some(now + 1000.)
        } else {
            None
        };
    }
    pub fn hide(&mut self) {
        if !self.auto_hide {
            return;
        }
        self.hide_at = None;
        self.active = false;
    }
    pub fn expire(&mut self, now: f64) -> bool {
        if self.hide_at.is_some_and(|at| now >= at) {
            self.hide();
            true
        } else {
            false
        }
    }
    pub fn geometry(&self, now: f64) -> Option<(f64, f64)> {
        let target = self.target?;
        let height = self.size[0];
        let cut_top = height * self.bottom.squish(now).clamp(0., MAX_SQUISH);
        let cut_bottom = height * self.top.squish(now).clamp(0., MAX_SQUISH);
        Some((
            PAD + (target.track_height - height) * target.ratio + cut_top,
            height - cut_top - cut_bottom,
        ))
    }
    pub fn on_scroll(&mut self, scroll: f64, now: f64, reduced_motion: bool) {
        let max = self.content_height - self.viewport_height;
        let previous = self.scroll_top;
        self.scroll_top = scroll;
        if max > 1. && scroll >= max - 1. && previous < max - 1. && now - self.bottom.wheel < 400. {
            self.bottom.bump(now, true, reduced_motion);
        } else if max > 1. && scroll <= 0. && previous > 0. && now - self.top.wheel < 400. {
            self.top.bump(now, true, reduced_motion);
        }
        if let Some(target) = &mut self.target
            && max > 1.
        {
            target.ratio = (scroll / max).clamp(0., 1.);
        }
        if scroll != previous {
            self.activity(now);
        }
    }
    /// DOM deltaMode: 0=pixels, 1=lines, 2=pages. Source force treats only lines specially.
    pub fn on_wheel(&mut self, delta: f64, mode: u8, now: f64, reduced_motion: bool) {
        let max = self.content_height - self.viewport_height;
        if max <= 1. || delta == 0. {
            return;
        }
        self.activity(now);
        let down = delta > 0.;
        let edge = if down {
            &mut self.bottom
        } else {
            &mut self.top
        };
        let fresh = now - edge.wheel > 200.;
        edge.wheel = now;
        edge.force = (if fresh { 0. } else { edge.force })
            .max(delta.abs() * if mode == 1 { 16. } else { 1. });
        if if down {
            self.scroll_top < max - 1.
        } else {
            self.scroll_top > 0.
        } {
            return;
        }
        edge.bump(now, fresh, reduced_motion);
    }
    pub fn on_track_wheel(
        &mut self,
        delta: f64,
        mode: u8,
        now: f64,
        reduced_motion: bool,
    ) -> Option<f64> {
        if !self.auto_hide || !self.visible || delta == 0. {
            return None;
        }
        self.on_wheel(delta, mode, now, reduced_motion);
        Some(
            delta
                * match mode {
                    1 => 16.,
                    2 => self.viewport_height,
                    _ => 1.,
                },
        )
    }
    /// Returns the requested smooth page displacement when the track is pressed.
    pub fn pointer_down(
        &mut self,
        y: f64,
        track_top: f64,
        thumb: bool,
        left: bool,
        now: f64,
    ) -> Option<f64> {
        if !self.visible || !left {
            return None;
        }
        if !thumb {
            self.activity(now);
            let target = self.target?;
            let thumb_top = PAD + (target.track_height - self.size[0]) * target.ratio;
            return Some(if y - track_top < thumb_top { -0.9 } else { 0.9 } * self.viewport_height);
        }
        self.drag = Some(Drag {
            y,
            scroll: self.scroll_top,
        });
        self.activity(now);
        None
    }
    /// Unclamped requested scroll position; the viewport clamps it, as in Source.
    pub fn pointer_move(&self, y: f64) -> Option<f64> {
        let drag = self.drag?;
        let target = self.target?;
        if !self.visible {
            return None;
        }
        Some(
            drag.scroll + (y - drag.y) * target.max / (target.track_height - target.height).max(1.),
        )
    }
    pub fn pointer_up(&mut self, now: f64) {
        if self.drag.take().is_some() {
            self.activity(now);
        }
    }
    pub fn wake(&mut self, now: f64) {
        self.last = now;
    }
    pub fn tick(&mut self, now: f64, reduced_motion: bool) -> bool {
        let dt = ((now - self.last) / 1000.).clamp(0., 0.032);
        self.last = now;
        let goal = self.target.map_or(self.size[0], |target| target.height);
        if reduced_motion {
            self.size = [goal, 0.];
        }
        let steps = (dt / 0.008).ceil().max(1.) as usize;
        let step = dt / steps as f64;
        for _ in 0..steps {
            self.size[1] += ((goal - self.size[0]) * 260. - self.size[1] * 32.) * step;
            self.size[0] += self.size[1] * step;
        }
        let moving = (goal - self.size[0]).abs() > 0.05 || self.size[1].abs() > 0.05;
        if !moving {
            self.size = [goal, 0.];
        }
        moving
            || now - self.top.start < SQUISH_DURATION
            || now - self.bottom.start < SQUISH_DURATION
    }
    pub fn animation_pending(&self, now: f64) -> bool {
        self.target
            .is_some_and(|target| self.size[0] != target.height)
            || now - self.top.start < SQUISH_DURATION
            || now - self.bottom.start < SQUISH_DURATION
    }
}
