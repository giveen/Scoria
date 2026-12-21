//! Pure enter-motion model for transcript pills, matching Source notepad/memory/routines/calendar.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PillKind {
    Note,
    Memory,
    Routine,
    Calendar,
}

impl PillKind {
    pub fn from_role(role: &str) -> Option<Self> {
        match role {
            "noted" | "reminder" => Some(Self::Note),
            "memory" => Some(Self::Memory),
            "routine" => Some(Self::Routine),
            "calendar" => Some(Self::Calendar),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PillFrame {
    pub room: f32,
    pub pill_opacity: f32,
    pub pill_scale: f32,
    pub label_opacity: f32,
    pub label_shift_x: f32,
    pub text_opacity: f32,
    pub text_shift_x: f32,
    pub chip_opacity: f32,
    pub chip_scale: f32,
    pub go_opacity: f32,
    pub go_scale: f32,
}

struct Timing {
    room: f64,
    settle: f64,
    label_at: f64,
    label_dur: f64,
    label_opacity_at: f64,
    text_at: f64,
    text_dur: f64,
    text_opacity_at: f64,
    chip: Option<(f64, f64)>,
    go_at: f64,
    go_dur: f64,
}

impl PillKind {
    fn timing(self) -> Timing {
        match self {
            Self::Note => Timing {
                room: 460.,
                settle: 520.,
                label_at: 200.,
                label_dur: 320.,
                label_opacity_at: 0.4,
                text_at: 392.,
                text_dur: 620.,
                text_opacity_at: 0.3,
                chip: None,
                go_at: 520.,
                go_dur: 360.,
            },
            Self::Memory => Timing {
                room: 360.,
                settle: 520.,
                label_at: 220.,
                label_dur: 520.,
                label_opacity_at: 0.35,
                text_at: 0.,
                text_dur: 0.,
                text_opacity_at: 1.,
                chip: None,
                go_at: 460.,
                go_dur: 360.,
            },
            Self::Routine | Self::Calendar => Timing {
                room: 460.,
                settle: 520.,
                label_at: 200.,
                label_dur: 320.,
                label_opacity_at: 0.4,
                text_at: 460.,
                text_dur: 620.,
                text_opacity_at: 0.3,
                chip: Some((300., 420.)),
                go_at: 560.,
                go_dur: 360.,
            },
        }
    }
}

fn cubic_local(x: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    crate::scrollbar::cubic_bezier(x, x1, y1, x2, y2)
}

fn room_ease(x: f64) -> f64 {
    cubic_local(x, 0.32, 0.72, 0., 1.)
}

fn pop_ease(x: f64) -> f64 {
    cubic_local(x, 0.34, 1.45, 0.64, 1.)
}

fn out_ease(x: f64) -> f64 {
    cubic_local(x, 0.22, 1., 0.36, 1.)
}

fn delayed(t: f64, start: f64, duration: f64) -> f64 {
    if t <= start {
        0.
    } else {
        ((t - start) / duration).clamp(0., 1.)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PillTimeline {
    pub kind: PillKind,
}

impl PillTimeline {
    pub fn new(kind: PillKind) -> Self {
        Self { kind }
    }

    pub fn total_ms(self) -> f64 {
        let timing = self.kind.timing();
        let chip_end = timing
            .chip
            .map(|(at, duration)| at + duration)
            .unwrap_or(0.);
        [
            timing.room,
            timing.settle,
            timing.label_at + timing.label_dur,
            timing.text_at + timing.text_dur,
            chip_end,
            timing.go_at + timing.go_dur,
        ]
        .into_iter()
        .fold(0., f64::max)
    }

    /// Evaluate every animated part at absolute elapsed time in milliseconds.
    pub fn frame(self, elapsed: f64) -> PillFrame {
        let timing = self.kind.timing();
        let room = room_ease(delayed(elapsed, 0., timing.room)) as f32;
        let settle = pop_ease(delayed(elapsed, 0., timing.settle));
        let pill_opacity = (settle / 0.45).clamp(0., 1.) as f32;
        let pill_scale = (0.9 + 0.1 * ((settle - 0.45) / 0.55).clamp(0., 1.)) as f32;
        let label_e = out_ease(delayed(elapsed, timing.label_at, timing.label_dur));
        let label_opacity = (label_e / timing.label_opacity_at).clamp(0., 1.) as f32;
        let (text_e, text_opacity_at) = if timing.text_dur > 0. {
            (
                out_ease(delayed(elapsed, timing.text_at, timing.text_dur)),
                timing.text_opacity_at,
            )
        } else {
            // Memory's words are its only label and use the label animation.
            (
                out_ease(delayed(elapsed, timing.label_at, timing.label_dur)),
                timing.label_opacity_at,
            )
        };
        let text_opacity = (text_e / text_opacity_at).clamp(0., 1.) as f32;
        let (chip_e, chip_scale) = timing
            .chip
            .map(|(at, duration)| {
                let e = pop_ease(delayed(elapsed, at, duration));
                (e as f32, 0.8 + 0.2 * e as f32)
            })
            .unwrap_or((1., 1.));
        let go_e = pop_ease(delayed(elapsed, timing.go_at, timing.go_dur));
        PillFrame {
            room,
            pill_opacity,
            pill_scale,
            label_opacity,
            label_shift_x: -6. * (1. - label_opacity),
            text_opacity,
            text_shift_x: -6. * (1. - text_opacity),
            chip_opacity: chip_e,
            chip_scale,
            go_opacity: go_e as f32,
            go_scale: 0.86 + 0.14 * go_e as f32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_match_source_keyframes() {
        assert_eq!(PillTimeline::new(PillKind::Note).total_ms(), 1012.);
        assert_eq!(PillTimeline::new(PillKind::Memory).total_ms(), 820.);
        assert_eq!(PillTimeline::new(PillKind::Routine).total_ms(), 1080.);
        assert_eq!(PillTimeline::new(PillKind::Calendar).total_ms(), 1080.);
    }

    #[test]
    fn frames_start_hidden_and_end_at_rest() {
        for kind in [
            PillKind::Note,
            PillKind::Memory,
            PillKind::Routine,
            PillKind::Calendar,
        ] {
            let timeline = PillTimeline::new(kind);
            let start = timeline.frame(0.);
            assert_eq!(start.room, 0.);
            assert_eq!(start.pill_opacity, 0.);
            assert_eq!(start.pill_scale, 0.9);
            assert_eq!(start.label_opacity, 0.);
            assert_eq!(start.text_opacity, 0.);
            assert_eq!(start.go_opacity, 0.);
            assert_eq!(start.go_scale, 0.86);
            let end = timeline.frame(timeline.total_ms());
            assert_eq!(end.room, 1.);
            assert_eq!(end.label_opacity, 1.);
            assert_eq!(end.text_opacity, 1.);
            assert_eq!(end.chip_opacity, 1.);
            assert_eq!(end.go_opacity, 1.);
            assert!((end.pill_opacity - 1.).abs() < 1e-6);
            assert!((end.pill_scale - 1.).abs() < 1e-6);
            assert!((end.go_scale - 1.).abs() < 1e-6);
            assert!((end.chip_scale - 1.).abs() < 1e-6);
        }
    }

    #[test]
    fn delays_order_parts_as_source() {
        let note = PillTimeline::new(PillKind::Note).frame(240.);
        assert!(note.label_opacity > 0.);
        assert_eq!(note.text_opacity, 0.);
        let text = PillTimeline::new(PillKind::Note).frame(430.);
        assert!(text.text_opacity > 0.);
        let memory = PillTimeline::new(PillKind::Memory).frame(240.);
        assert!(memory.label_opacity > 0.);
        assert_eq!(memory.text_opacity, memory.label_opacity);
        let routine = PillTimeline::new(PillKind::Routine);
        assert_eq!(routine.frame(290.).chip_opacity, 0.);
        assert!(routine.frame(340.).chip_opacity > 0.);
        assert_eq!(routine.frame(450.).text_opacity, 0.);
        assert!(routine.frame(490.).text_opacity > 0.);
        assert_eq!(routine.frame(550.).go_opacity, 0.);
        assert!(routine.frame(600.).go_opacity > 0.);
    }

    #[test]
    fn role_classification_matches_pill_kinds() {
        assert_eq!(PillKind::from_role("noted"), Some(PillKind::Note));
        assert_eq!(PillKind::from_role("reminder"), Some(PillKind::Note));
        assert_eq!(PillKind::from_role("memory"), Some(PillKind::Memory));
        assert_eq!(PillKind::from_role("routine"), Some(PillKind::Routine));
        assert_eq!(PillKind::from_role("calendar"), Some(PillKind::Calendar));
        assert_eq!(PillKind::from_role("assistant"), None);
    }
}
