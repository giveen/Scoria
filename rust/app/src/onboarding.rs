//! Native startup splash, welcome tour, provider onboarding, and What's New reader
//! (`splash.js`, `welcome-tour.js`, `whats-new.js`).
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};

pub const SPLASH_MIN_MS: u64 = 420;
pub const SPLASH_FADE_MS: u64 = 320;
pub const RELEASES_URL: &str = "https://github.com/giveen/Scoria/releases";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseFeature {
    pub key: &'static str,
    pub picture: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseChange {
    pub key: &'static str,
    pub icon: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseNotes {
    pub version: &'static str,
    pub features: &'static [ReleaseFeature],
    pub changes: &'static [ReleaseChange],
}

pub const RELEASES: &[ReleaseNotes] = &[
    ReleaseNotes {
        version: "1.6.2",
        features: &[],
        changes: &[
            ReleaseChange {
                key: "web",
                icon: "local",
            },
            ReleaseChange {
                key: "mirror",
                icon: "vision",
            },
            ReleaseChange {
                key: "goal",
                icon: "agent",
            },
            ReleaseChange {
                key: "helpers",
                icon: "model",
            },
            ReleaseChange {
                key: "qwen",
                icon: "speed",
            },
            ReleaseChange {
                key: "fixes",
                icon: "fix",
            },
        ],
    },
    ReleaseNotes {
        version: "1.6.1",
        features: &[],
        changes: &[
            ReleaseChange {
                key: "language",
                icon: "language",
            },
            ReleaseChange {
                key: "consumer",
                icon: "agent",
            },
            ReleaseChange {
                key: "antigravity",
                icon: "model",
            },
            ReleaseChange {
                key: "credits",
                icon: "cost",
            },
            ReleaseChange {
                key: "safety",
                icon: "safety",
            },
            ReleaseChange {
                key: "fixes",
                icon: "fix",
            },
        ],
    },
    ReleaseNotes {
        version: "1.6.0",
        features: &[
            ReleaseFeature {
                key: "compare",
                picture: "compare",
            },
            ReleaseFeature {
                key: "fuse",
                picture: "fuse",
            },
        ],
        changes: &[
            ReleaseChange {
                key: "second",
                icon: "model",
            },
            ReleaseChange {
                key: "browser",
                icon: "vision",
            },
            ReleaseChange {
                key: "fixes",
                icon: "fix",
            },
        ],
    },
    ReleaseNotes {
        version: "1.5.9",
        features: &[
            ReleaseFeature {
                key: "chat",
                picture: "chat",
            },
            ReleaseFeature {
                key: "code",
                picture: "code",
            },
            ReleaseFeature {
                key: "text",
                picture: "text",
            },
            ReleaseFeature {
                key: "providers",
                picture: "providers",
            },
        ],
        changes: &[
            ReleaseChange {
                key: "languages",
                icon: "language",
            },
            ReleaseChange {
                key: "memory",
                icon: "memory",
            },
            ReleaseChange {
                key: "fixes",
                icon: "fix",
            },
        ],
    },
    ReleaseNotes {
        version: "1.5.8",
        features: &[
            ReleaseFeature {
                key: "calendar",
                picture: "calendar",
            },
            ReleaseFeature {
                key: "notes",
                picture: "notes",
            },
            ReleaseFeature {
                key: "tactics",
                picture: "tactics",
            },
        ],
        changes: &[
            ReleaseChange {
                key: "sendnow",
                icon: "agent",
            },
            ReleaseChange {
                key: "browser",
                icon: "language",
            },
            ReleaseChange {
                key: "fixes",
                icon: "fix",
            },
        ],
    },
    ReleaseNotes {
        version: "1.5.7",
        features: &[
            ReleaseFeature {
                key: "rules",
                picture: "rules",
            },
            ReleaseFeature {
                key: "widgets",
                picture: "widgets",
            },
        ],
        changes: &[
            ReleaseChange {
                key: "browser",
                icon: "language",
            },
            ReleaseChange {
                key: "economy",
                icon: "cost",
            },
            ReleaseChange {
                key: "fixes",
                icon: "fix",
            },
        ],
    },
    ReleaseNotes {
        version: "1.5.6",
        features: &[
            ReleaseFeature {
                key: "economy",
                picture: "economy",
            },
            ReleaseFeature {
                key: "ghost",
                picture: "ghost",
            },
            ReleaseFeature {
                key: "books",
                picture: "books",
            },
            ReleaseFeature {
                key: "stats",
                picture: "stats",
            },
        ],
        changes: &[
            ReleaseChange {
                key: "memory",
                icon: "memory",
            },
            ReleaseChange {
                key: "models",
                icon: "model",
            },
            ReleaseChange {
                key: "local",
                icon: "local",
            },
            ReleaseChange {
                key: "fixes",
                icon: "fix",
            },
        ],
    },
];

pub fn release_for(version: &str) -> Option<&'static ReleaseNotes> {
    RELEASES.iter().find(|r| r.version == version)
}

/// Resolve a `whats-new/<version>/<picture>-<theme>-<locale>.png` file, falling back to `en`.
pub fn whats_new_picture_path(
    root: &Path,
    version: &str,
    picture: &str,
    light: bool,
    locale: &str,
) -> Option<PathBuf> {
    let theme = if light { "light" } else { "dark" };
    let base = root.join("whats-new").join(version);
    for lang in [locale, "en"] {
        let candidate = base.join(format!("{picture}-{theme}-{lang}.png"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn should_show_whats_new(
    store: &Store,
    current_version: &str,
    has_existing_chats: bool,
) -> Result<bool> {
    if release_for(current_version).is_none() {
        return Ok(false);
    }
    let seen = store
        .read("news")?
        .and_then(|v| v["version"].as_str().map(str::to_owned));
    if seen.as_deref() == Some(current_version) {
        return Ok(false);
    }
    let tour_seen = store
        .read("tour")?
        .and_then(|v| v["seen"].as_bool())
        .unwrap_or(false);
    let fresh_install = seen.is_none() && !has_existing_chats && !tour_seen;
    Ok(!fresh_install)
}

pub fn mark_whats_new_seen(store: &Store, version: &str, now_ms: i64) -> Result<()> {
    store.write("news", &json!({"version": version, "at": now_ms}))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WelcomeTour {
    pub step: usize,
    pub total_steps: usize,
    pub completed: bool,
    pub provider_ready: bool,
}

impl WelcomeTour {
    pub const DEFAULT_STEPS: usize = 4;

    pub fn load(store: &Store, has_existing_chats: bool, provider_ready: bool) -> Result<Self> {
        let seen = store
            .read("tour")?
            .and_then(|v| v["seen"].as_bool())
            .unwrap_or(false);
        Ok(Self {
            step: 0,
            total_steps: Self::DEFAULT_STEPS,
            completed: seen || has_existing_chats,
            provider_ready,
        })
    }

    pub fn next(&mut self) {
        if self.step + 1 < self.total_steps {
            self.step += 1;
        } else {
            self.completed = true;
        }
    }

    pub fn prev(&mut self) {
        if self.step > 0 {
            self.step -= 1;
        }
    }

    pub fn finish(&mut self, store: &Store, now_ms: i64) -> Result<()> {
        self.completed = true;
        store.write("tour", &json!({"seen": true, "at": now_ms}))
    }
}
