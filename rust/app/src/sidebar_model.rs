//! Pure sidebar presentation rules, independent of window and persistence ownership.

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Trimmed {
    pub indices: Vec<usize>,
    pub more: bool,
    pub hidden: usize,
}

/// Source ChatList.trim counts whole root families, preserving a visible pane's family.
pub fn trim(depths: &[usize], shown: &[usize], opened: bool, searching: bool) -> Trimmed {
    let mut roots = 0;
    let end = depths
        .iter()
        .position(|depth| {
            if *depth == 0 {
                roots += 1;
            }
            roots > 5
        })
        .unwrap_or(depths.len());
    if searching || end == depths.len() {
        return Trimmed {
            indices: (0..depths.len()).collect(),
            more: false,
            hidden: 0,
        };
    }
    let mut indices: Vec<_> = (0..if opened { depths.len() } else { end }).collect();
    if !opened {
        // Source picks the first currently shown row in list order, not every split pane.
        if let Some(active) = (0..depths.len()).find(|index| shown.contains(index)) {
            let start = (0..=active)
                .rev()
                .find(|index| depths[*index] == 0)
                .unwrap_or(0);
            let end = (start + 1..depths.len())
                .find(|index| depths[*index] == 0)
                .unwrap_or(depths.len());
            for index in start..end {
                if !indices.contains(&index) {
                    indices.push(index);
                }
            }
        }
    }
    let hidden = depths.len() - indices.len();
    Trimmed {
        indices,
        more: true,
        hidden,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Age {
    Now,
    Minutes(i64),
    Hours(i64),
    Days(i64),
    Weeks(i64),
    Date,
}

/// Exact source boundaries; date/translated text is formatted by the owning UI.
pub fn age(time: i64, now: i64) -> Age {
    let elapsed = now.saturating_sub(time).max(0);
    match elapsed {
        0..60_000 => Age::Now,
        60_000..3_600_000 => Age::Minutes(elapsed / 60_000),
        3_600_000..86_400_000 => Age::Hours(elapsed / 3_600_000),
        86_400_000..604_800_000 => Age::Days(elapsed / 86_400_000),
        604_800_000..3_024_000_000 => Age::Weeks(elapsed / 604_800_000),
        _ => Age::Date,
    }
}

/// Search and an unsent draft expand a saved collapsed Home/Project group temporarily.
pub fn collapsed(saved: bool, searching: bool, draft: bool) -> bool {
    saved && !searching && !draft
}

#[derive(serde::Deserialize)]
struct DateWords {
    months: Vec<String>,
    weekdays: Vec<String>,
    hours: Vec<String>,
}
fn date_words(locale: &str) -> &'static DateWords {
    static WORDS: std::sync::LazyLock<std::collections::BTreeMap<String, DateWords>> =
        std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!("../../assets/sidebar-dates.json"))
                .expect("source Intl sidebar date data")
        });
    WORDS.get(locale).unwrap_or(&WORDS["en"])
}
pub fn month_day(locale: &str, month: u32, day: u32) -> String {
    date_words(locale)
        .months
        .get(month.saturating_sub(1) as usize)
        .map(|template| template.replace("{day}", &day.to_string()))
        .unwrap_or_default()
}
pub fn weekday(locale: &str, sunday_index: u32) -> String {
    date_words(locale)
        .weekdays
        .get(sunday_index as usize)
        .cloned()
        .unwrap_or_default()
}
pub fn clock(locale: &str, hour: u32, minute: u32) -> String {
    date_words(locale)
        .hours
        .get(hour as usize)
        .map(|template| template.replace("{minute}", &format!("{minute:02}")))
        .unwrap_or_default()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SectionKind {
    Routines,
    Pinned,
    Loose,
    Home,
    Project(usize),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Section {
    pub kind: SectionKind,
    pub indices: Vec<usize>,
    pub depths: Vec<usize>,
}

/// Main sidebar sections before the separately flat Archive/Trash rows.
/// Caller supplies visible title/label matches so protected title ownership stays in the UI.
pub fn sections(
    library: &crate::model::Library,
    plain: bool,
    query: &str,
    home_label: &str,
    case_insensitive: bool,
    matches: impl Fn(&crate::model::Chat) -> bool,
    next_run: impl Fn(&str) -> Option<i64>,
) -> Vec<Section> {
    use crate::chat_tree::{self, Node};
    let path_eq = |a: &str, b: &str| {
        if case_insensitive {
            a.to_lowercase() == b.to_lowercase()
        } else {
            a == b
        }
    };
    let within =
        |chat: &crate::model::Chat, path: &str| chat.space.is_none() && path_eq(&chat.folder, path);
    let main: Vec<_> = library
        .chats
        .iter()
        .enumerate()
        .filter(|(_, chat)| {
            !chat.temporary
                && !chat.archived
                && !chat.trashed
                && (chat.extra.get("kind").and_then(serde_json::Value::as_str) == Some("chat"))
                    == plain
                && matches(chat)
        })
        .map(|(index, _)| index)
        .collect();
    let routine = |index: usize| {
        library.chats[index]
            .extra
            .get("routine")
            .is_some_and(crate::localization::js_truthy)
    };
    let mut routines: Vec<_> = main
        .iter()
        .copied()
        .filter(|index| !library.chats[*index].pinned && routine(*index))
        .collect();
    routines.sort_by_key(|index| {
        (
            next_run(&library.chats[*index].id).unwrap_or(i64::MAX),
            std::cmp::Reverse(library.chats[*index].updated),
        )
    });
    let mut result = Vec::new();
    if query.is_empty() || !routines.is_empty() {
        result.push(Section {
            kind: SectionKind::Routines,
            depths: vec![0; routines.len()],
            indices: routines,
        });
    }
    let make = |kind, indices: Vec<usize>| {
        let nodes: Vec<_> = indices
            .iter()
            .map(|index| {
                let chat = &library.chats[*index];
                Node {
                    id: &chat.id,
                    parent: chat.extra.get("fork").and_then(serde_json::Value::as_str),
                    updated: chat.updated,
                }
            })
            .collect();
        let rows = chat_tree::tree(&nodes);
        Section {
            kind,
            indices: rows.iter().map(|row| indices[row.index]).collect(),
            depths: rows.iter().map(|row| row.depth).collect(),
        }
    };
    let pinned: Vec<_> = main
        .iter()
        .copied()
        .filter(|index| library.chats[*index].pinned)
        .collect();
    if !pinned.is_empty() {
        result.push(make(SectionKind::Pinned, pinned));
    }
    let loose: Vec<_> = main
        .iter()
        .copied()
        .filter(|index| {
            let chat = &library.chats[*index];
            !chat.pinned && !routine(*index) && (plain || chat.space.is_some())
        })
        .collect();
    if plain {
        if !loose.is_empty() {
            result.push(make(SectionKind::Loose, loose));
        }
    } else {
        if query.is_empty() || !loose.is_empty() || home_label.to_lowercase().contains(query) {
            result.push(make(SectionKind::Home, loose));
        }
        let mut folders: Vec<_> = library
            .folders
            .iter()
            .enumerate()
            .filter_map(|(index, folder)| {
                let path = folder["path"].as_str()?;
                let chats: Vec<_> = main
                    .iter()
                    .copied()
                    .filter(|index| {
                        !library.chats[*index].pinned && within(&library.chats[*index], path)
                    })
                    .collect();
                if !query.is_empty()
                    && chats.is_empty()
                    && !folder["name"]
                        .as_str()
                        .unwrap_or_default()
                        .to_lowercase()
                        .contains(query)
                {
                    return None;
                }
                let activity = library
                    .chats
                    .iter()
                    .filter(|chat| within(chat, path))
                    .map(|chat| chat.updated)
                    .fold(folder["added"].as_i64().unwrap_or(0), i64::max);
                Some((index, chats, activity))
            })
            .collect();
        folders.sort_by_key(|(_, _, activity)| std::cmp::Reverse(*activity));
        for (index, chats, _) in folders {
            result.push(make(SectionKind::Project(index), chats));
        }
    }
    result
}
