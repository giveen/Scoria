//! Pure thread-scroll behavior from Source `chat.js` and `scroll-button.js`.

use std::collections::{HashMap, VecDeque};

pub const FOLLOW_DISTANCE: f64 = 48.;
pub const BOTTOM_SHOW: f64 = 120.;
pub const SCROLL_MEMORY: usize = 64;

/// `scrollTop` is measured downward from the top, as in the DOM.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThreadScrollState {
    pub last_top: f64,
    pub follow: bool,
    pub bottom_shown: bool,
}

impl Default for ThreadScrollState {
    fn default() -> Self {
        Self {
            last_top: 0.,
            follow: true,
            bottom_shown: false,
        }
    }
}

impl ThreadScrollState {
    pub fn restore(&mut self, scroll_top: Option<f64>, follow: bool) {
        self.last_top = scroll_top.unwrap_or(0.).max(0.);
        self.follow = follow;
        self.bottom_shown = false;
    }

    /// Source `onScroll`: near the bottom follows; scrolling up leaves follow.
    pub fn on_scroll(&mut self, top: f64, distance: f64) -> bool {
        let before = *self;
        let top = top.max(0.);
        let distance = distance.max(0.);
        if distance <= FOLLOW_DISTANCE {
            self.follow = true;
        } else if top < self.last_top - 1. {
            self.follow = false;
        }
        self.last_top = top;
        self.bottom_shown = !self.follow && distance > BOTTOM_SHOW;
        before != *self
    }

    /// Source `syncBottom` after layout changes.
    pub fn sync_bottom(&mut self, distance: f64) {
        self.bottom_shown = !self.follow && distance.max(0.) > BOTTOM_SHOW;
    }

    pub fn jump(&mut self) {
        self.follow = true;
        self.bottom_shown = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMemoryEntry {
    pub scroll_top: f64,
    pub follow: bool,
}

/// Insertion-ordered map capped at `SCROLL_MEMORY` (Source `Map` + delete/set).
#[derive(Default, Debug)]
pub struct ScrollMemoryStore {
    order: VecDeque<String>,
    entries: HashMap<String, ScrollMemoryEntry>,
}

impl ScrollMemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn remember(&mut self, id: &str, scroll_top: f64, follow: bool) {
        if let Some(existing) = self.entries.get_mut(id) {
            existing.scroll_top = scroll_top.max(0.);
            existing.follow = follow;
            if let Some(at) = self.order.iter().position(|key| key == id) {
                self.order.remove(at);
            }
            self.order.push_back(id.to_owned());
        } else {
            self.order.push_back(id.to_owned());
            self.entries.insert(
                id.to_owned(),
                ScrollMemoryEntry {
                    scroll_top: scroll_top.max(0.),
                    follow,
                },
            );
        }
        while self.order.len() > SCROLL_MEMORY {
            if let Some(oldest) = self.order.pop_front() {
                self.entries.remove(&oldest);
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<ScrollMemoryEntry> {
        self.entries.get(id).copied()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolling_up_leaves_follow_and_shows_button_only_far_from_bottom() {
        let mut state = ThreadScrollState::default();
        state.on_scroll(10., 500.);
        assert!(
            state.follow,
            "moving downward keeps follow until far from bottom"
        );
        assert!(!state.bottom_shown);
        // Scrolling upward means DOM `top` decreases.
        state.restore(Some(500.), true);
        assert!(state.on_scroll(400., 300.));
        assert!(!state.follow);
        assert!(state.bottom_shown);
        state.on_scroll(300., 60.);
        assert!(!state.follow);
        assert!(!state.bottom_shown);
        state.on_scroll(290., 48.);
        assert!(state.follow);
        assert!(!state.bottom_shown);
    }

    #[test]
    fn small_downward_moves_keep_follow_state_and_bottom_threshold_holds() {
        let mut state = ThreadScrollState::default();
        state.restore(Some(100.), false);
        state.on_scroll(110., 100.);
        assert!(!state.follow);
        assert!(!state.bottom_shown, "threshold is strictly more than 120");
        state.on_scroll(110., 121.);
        assert!(state.bottom_shown);
        state.on_scroll(120., 121.);
        assert!(state.bottom_shown);
        state.on_scroll(500., 47.);
        assert!(state.follow);
        assert!(!state.bottom_shown);
    }

    #[test]
    fn scroll_memory_is_insertion_ordered_and_capped() {
        let mut memory = ScrollMemoryStore::new();
        for index in 0..SCROLL_MEMORY {
            memory.remember(&format!("chat-{index}"), index as f64, index % 2 == 0);
        }
        assert_eq!(memory.len(), SCROLL_MEMORY);
        memory.remember("chat-0", 999., false);
        memory.remember("chat-new", 5., true);
        assert_eq!(memory.len(), SCROLL_MEMORY);
        assert_eq!(
            memory.get("chat-0"),
            Some(ScrollMemoryEntry {
                scroll_top: 999.,
                follow: false
            })
        );
        assert!(
            memory.get("chat-1").is_none(),
            "least recently remembered evicted"
        );
        assert_eq!(
            memory.get("chat-new"),
            Some(ScrollMemoryEntry {
                scroll_top: 5.,
                follow: true
            })
        );
    }
}
