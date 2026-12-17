use super::*;
use scoria::{
    chat_tree::{self, Group, Node},
    model::Chat,
};

fn group(chat: &Chat) -> Group<'_> {
    Group {
        pinned: chat.pinned,
        routine: chat
            .extra
            .get("routine")
            .is_some_and(scoria::localization::js_truthy),
        home: chat.space.is_some(),
        folder: &chat.folder,
    }
}
impl Scoria {
    fn sidebar_section(&self, key: &str) -> AnyElement {
        div()
            .px(px(12.))
            .py(px(8.))
            .text_size(px(14.))
            .child(self.hint(self.t(key)))
            .into_any_element()
    }
    fn sidebar_match(&self, chat: &Chat, query: &str, labels: bool) -> bool {
        if query.is_empty() {
            return true;
        }
        let title = self
            .unlocked
            .get(&chat.id)
            .map(|(_, title)| title.as_str())
            .unwrap_or(&chat.title);
        title.to_lowercase().contains(query)
            || labels
                && chat
                    .extra
                    .get("label")
                    .and_then(Value::as_str)
                    .is_some_and(|label| label.to_lowercase().contains(query))
    }
    pub(super) fn sidebar_archived(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        if matches!(self.view.as_str(), "archive" | "trash") {
            return Vec::new();
        }
        let mut rows = Vec::new();
        for trash in [false, true] {
            let mut chats: Vec<_> = self
                .library
                .chats
                .iter()
                .filter(|chat| {
                    !chat.temporary
                        && self.workspace_matches(chat)
                        && if trash {
                            chat.trashed
                        } else {
                            chat.archived && !chat.trashed
                        }
                })
                .filter(|chat| self.sidebar_match(chat, query.trim(), false))
                .collect();
            chats.sort_by_key(|chat| std::cmp::Reverse(chat.updated));
            if chats.is_empty() {
                continue;
            }
            rows.push(self.sidebar_section(if trash {
                "chats.trash"
            } else {
                "chats.archived"
            }));
            rows.extend(
                chats
                    .into_iter()
                    .map(|chat| self.sidebar_chat_row(chat, 0, cx)),
            );
        }
        rows
    }
    pub(super) fn sidebar_chats(&self, query: &str, cx: &Context<Self>) -> Vec<AnyElement> {
        let query = query.trim();
        let p = self.palette();
        let flat = matches!(self.view.as_str(), "archive" | "trash");
        let plain = self.workspace_mode.state.mode == scoria::workspace_mode::Mode::Chat;
        let chats: Vec<_> = self
            .library
            .chats
            .iter()
            .filter(|chat| {
                !chat.temporary
                    && self.workspace_matches(chat)
                    && match self.view.as_str() {
                        "archive" => chat.archived && !chat.trashed,
                        "trash" => chat.trashed,
                        _ => !chat.archived && !chat.trashed,
                    }
            })
            .filter(|chat| self.sidebar_match(chat, query, !flat))
            .collect();
        let mut ordered = Vec::new();
        if flat {
            let mut visible = chats.clone();
            visible.sort_by_key(|chat| std::cmp::Reverse(chat.updated));
            ordered.extend(visible.into_iter().map(|chat| (chat, 0)));
        } else {
            for pinned in [true, false] {
                let visible: Vec<_> = chats
                    .iter()
                    .copied()
                    .filter(|chat| chat.pinned == pinned)
                    .collect();
                let by_id: std::collections::HashMap<_, _> = visible
                    .iter()
                    .map(|chat| (chat.id.as_str(), *chat))
                    .collect();
                let nodes: Vec<_> = visible
                    .iter()
                    .map(|chat| Node {
                        id: &chat.id,
                        updated: chat.updated,
                        parent: chat.extra.get("fork").and_then(Value::as_str).filter(|id| {
                            by_id.get(id).is_some_and(|parent| {
                                chat_tree::same_group(
                                    group(chat),
                                    group(parent),
                                    plain,
                                    !cfg!(target_os = "linux"),
                                )
                            })
                        }),
                    })
                    .collect();
                ordered.extend(
                    chat_tree::tree(&nodes)
                        .into_iter()
                        .map(|row| (visible[row.index], row.depth)),
                );
            }
        }
        if ordered.is_empty() {
            if self.library.chats.iter().any(|chat| {
                !chat.temporary
                    && self.workspace_matches(chat)
                    && (chat.archived || chat.trashed)
                    && self.sidebar_match(chat, query, false)
            }) {
                return Vec::new();
            }
            return vec![
                self.sidebar_section("chats.home"),
                div()
                    .h(px(32.))
                    .px(px(18.))
                    .flex()
                    .items_center()
                    .bg(rgb(p.raised))
                    .rounded(px(12.))
                    .text_size(px(14.))
                    .text_color(rgb(p.muted))
                    .child(self.t(if query.is_empty() {
                        "chat.new"
                    } else {
                        "chats.nothing"
                    }))
                    .into_any_element(),
            ];
        }
        let mut rows = Vec::new();
        let mut previous = None;
        for (chat, depth) in ordered {
            if previous.is_none() || (!flat && previous != Some(chat.pinned)) {
                rows.push(self.sidebar_section(if flat {
                    if self.view == "trash" {
                        "chats.trash"
                    } else {
                        "chats.archived"
                    }
                } else if chat.pinned {
                    "chats.pinned"
                } else {
                    "chats.home"
                }));
            }
            previous = Some(chat.pinned);
            rows.push(self.sidebar_chat_row(chat, depth, cx));
        }
        rows
    }
    fn sidebar_chat_row(&self, chat: &Chat, depth: usize, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let id = chat.id.clone();
        let keyboard = id.clone();
        let fork = chat
            .extra
            .get("fork")
            .and_then(Value::as_str)
            .is_some_and(|id| {
                !id.is_empty()
                    && self
                        .library
                        .chats
                        .iter()
                        .any(|source| source.id == id && !source.temporary)
            });
        let title = self
            .unlocked
            .get(&chat.id)
            .map(|(_, title)| title.as_str())
            .unwrap_or(if chat.extra.contains_key("lock") {
                "Protected chat"
            } else {
                &chat.title
            });
        let busy = self.active.as_ref() == Some(&chat.id) && self.busy
            || self.split.as_ref().is_some_and(|pane| {
                let pane = pane.read(cx);
                pane.active.as_ref() == Some(&chat.id) && pane.busy
            });
        let mark = if chat.extra.contains_key("lock") {
            "♙"
        } else if busy
            || chat
                .extra
                .get("quick")
                .is_some_and(scoria::localization::js_truthy)
        {
            "ϟ"
        } else if group(chat).routine {
            "◷"
        } else if fork {
            "↳"
        } else if chat.pinned {
            "⌖"
        } else {
            "•"
        };
        let branch = mark == "↳";
        div()
            .id(SharedString::from(format!("chat-{}", chat.id)))
            .role(Role::Button)
            .focusable()
            .tab_stop(true)
            .aria_label(title.to_owned())
            .flex()
            .gap(px(6.))
            .items_center()
            .h(px(34.))
            .pl(px(14. + depth as f32 * 16.))
            .pr(px(14.))
            .rounded(px(12.))
            .cursor_pointer()
            .text_size(px(14.))
            .truncate()
            .when(self.active.as_ref() == Some(&chat.id), |s| {
                s.bg(rgb(p.raised))
            })
            .hover(move |s| s.bg(rgb(p.raised)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.command(Command::Open(id.clone()), window, cx)
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    this.command(Command::Open(keyboard.clone()), window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(div().w(px(16.)).flex_shrink_0().child(if branch {
                svg()
                    .path("fork.svg")
                    .size(px(16.))
                    .text_color(rgb(p.muted))
                    .into_any_element()
            } else {
                div().child(mark).into_any_element()
            }))
            .child(div().flex_1().truncate().child(title.to_owned()))
            .into_any_element()
    }
}
