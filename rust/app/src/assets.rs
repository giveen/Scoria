use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if let Some(name) = path
            .strip_prefix("rules/")
            .and_then(|name| name.strip_suffix(".svg"))
        {
            let source = match name {
                "arrows" => Some(
                    "<svg viewBox=\"0 0 10 14\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M2.2 5.2L5 2.4l2.8 2.8M2.2 8.8L5 11.6l2.8-2.8\"/></svg>",
                ),
                "menu-check" => Some(
                    "<svg viewBox=\"0 0 12 12\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"M2.6 6.3l2.3 2.3 4.6-4.9\"/></svg>",
                ),
                _ => scoria::rules::editor::glyph(name),
            };
            // Source embeds these fragments in HTML. A standalone XML SVG needs its namespace.
            return Ok(source.map(|svg| {
                Cow::Owned(
                    svg.replacen("<svg ", "<svg xmlns=\"http://www.w3.org/2000/svg\" ", 1)
                        .into_bytes(),
                )
            }));
        }
        Ok(match path {
            "provider-back.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/provider-back.svg"
            ))),
            "ask-back.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/ask-back.svg"))),
            "ask-next.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/ask-next.svg"))),
            "ask-send.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/ask-send.svg"))),
            "ask-tick.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/ask-tick.svg"))),
            "message-rule.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/message-rule.svg"
            ))),
            "caption-ghost.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/caption-ghost.svg"
            ))),
            "caption-minimize.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/caption-minimize.svg"
            ))),
            "caption-maximize.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/caption-maximize.svg"
            ))),
            "caption-restore.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/caption-restore.svg"
            ))),
            "caption-close.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/caption-close.svg"
            ))),
            "size-smaller.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/size-smaller.svg"
            ))),
            "size-larger.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/size-larger.svg"
            ))),
            "approval-terminal.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/approval-terminal.svg"
            ))),
            "approval-folder.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/approval-folder.svg"
            ))),
            "approval-file.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/approval-file.svg"
            ))),
            "approval-globe.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/approval-globe.svg"
            ))),
            "key-eye-shown.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/key-eye-shown.svg"
            ))),
            "key-eye.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/key-eye.svg"))),
            "photo-previous.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/photo-previous.svg"
            ))),
            "photo-next.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/photo-next.svg"))),
            "scoria.png" => Some(Cow::Borrowed(include_bytes!("../../../desktop/icon.png"))),
            "message-download.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/message-download.svg"
            ))),
            "notify-speaker.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/notify-speaker.svg"
            ))),
            "notify-ghost.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/notify-ghost.svg"
            ))),
            "notify-stage-dark.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/notify-stage-dark.svg"
            ))),
            "notify-stage-light.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/notify-stage-light.svg"
            ))),
            "notes-list.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/notes-list.svg"))),
            "notes-grid.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/notes-grid.svg"))),
            "notes-compose.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/notes-compose.svg"
            ))),
            "notes-close.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/notes-close.svg"
            ))),
            "settings-close.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/settings-close.svg"
            ))),
            "general.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/general.svg"))),
            "composer.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/composer.svg"))),
            "notifications.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/notifications.svg"
            ))),
            "memory.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/memory.svg"))),
            "rules.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/rules.svg"))),
            "providers.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/providers.svg"))),
            "mcp.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/mcp.svg"))),
            "usage.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/usage.svg"))),
            "appearance.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/appearance.svg"))),
            "about.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/about.svg"))),
            "welcome-basalt.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/welcome-basalt.svg"
            ))),
            "welcome-dark.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/welcome-dark.svg"
            ))),
            "welcome-light.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/welcome-light.svg"
            ))),
            "frame-basalt.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/frame-basalt.svg"
            ))),
            "frame-dark.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/frame-dark.svg"))),
            "frame-light.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/frame-light.svg"
            ))),
            "brand-openai.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-openai.svg"
            ))),
            "brand-anthropic.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-anthropic.svg"
            ))),
            "brand-deepseek.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-deepseek.svg"
            ))),
            "brand-openrouter.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-openrouter.svg"
            ))),
            "brand-opencode.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-opencode.svg"
            ))),
            "brand-copilot.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-copilot.svg"
            ))),
            "brand-antigravity.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-antigravity.svg"
            ))),
            "brand-basalt.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-basalt.svg"
            ))),
            "sidebar-lock.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/sidebar-lock.svg"
            ))),
            "sidebar-lock-open.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/sidebar-lock-open.svg"
            ))),
            "sidebar-bolt.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/sidebar-bolt.svg"
            ))),
            "sidebar-pin.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/sidebar-pin.svg"
            ))),
            "sidebar-pin-on.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/sidebar-pin-on.svg"
            ))),
            "sidebar-more.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/sidebar-more.svg"
            ))),
            "sidebar-ghost.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/sidebar-ghost.svg"
            ))),
            "thread-bottom.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/thread-bottom.svg"
            ))),
            "fork.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/fork.svg"))),
            "routine.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/routine.svg"))),
            "calendar.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/calendar.svg"))),
            "split.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/split.svg"))),
            "composer-plus.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/composer-plus.svg"
            ))),
            "mode-ask.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/mode-ask.svg"))),
            "mode-auto.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/mode-auto.svg"))),
            "mode-full.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/mode-full.svg"))),
            "economy-leaf.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/economy-leaf.svg"
            ))),
            "composer-chat.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/composer-chat.svg"
            ))),
            "composer-folder.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/composer-folder.svg"
            ))),
            "skill.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/skill.svg"))),
            "folder-add.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/folder-add.svg"))),
            "trash.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/trash.svg"))),
            "pin.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/pin.svg"))),
            "chevron-down.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/chevron-down.svg"
            ))),
            "chevron-right.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/chevron-right.svg"
            ))),
            "chevron-up.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/chevron-up.svg"))),
            "pencil.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/pencil.svg"))),
            "padlock.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/padlock.svg"))),
            "shield.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/shield.svg"))),
            "shield-alert.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/shield-alert.svg"
            ))),
            "quote.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/quote.svg"))),
            "bubble.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/bubble.svg"))),
            "check.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/check.svg"))),
            "clip.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/clip.svg"))),
            "archive.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/archive.svg"))),
            "refresh.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/refresh.svg"))),
            "compact.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/compact.svg"))),
            "bars.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/bars.svg"))),
            "copy.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/copy.svg"))),
            "arrow-up-right.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/arrow-up-right.svg"
            ))),
            "resize-corner.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../assets/resize-corner.svg"
            ))),
            "brands/airbnb.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/airbnb.svg")))
            }
            "brands/airtable.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../../brands/airtable.svg"
            ))),
            "brands/analytics.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../../brands/analytics.svg"
            ))),
            "brands/counterstrike.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../../brands/counterstrike.svg"
            ))),
            "brands/dota2.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/dota2.svg"))),
            "brands/drive.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/drive.svg"))),
            "brands/gmail.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/gmail.svg"))),
            "brands/maps.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/maps.svg"))),
            "brands/notion.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/notion.svg")))
            }
            "brands/powerbi.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/powerbi.svg")))
            }
            "brands/reddit.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/reddit.svg")))
            }
            "brands/salesforce.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../../brands/salesforce.svg"
            ))),
            "brands/sheets.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/sheets.svg")))
            }
            "brands/slack.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/slack.svg"))),
            "brands/steam.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/steam.svg"))),
            "brands/stripe.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/stripe.svg")))
            }
            "brands/telegram.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../../brands/telegram.svg"
            ))),
            "brands/trello.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/trello.svg")))
            }
            "brands/tripadvisor.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../../brands/tripadvisor.svg"
            ))),
            "brands/whatsapp.svg" => Some(Cow::Borrowed(include_bytes!(
                "../../../brands/whatsapp.svg"
            ))),
            "brands/x.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/x.svg"))),
            "brands/xero.svg" => Some(Cow::Borrowed(include_bytes!("../../../brands/xero.svg"))),
            "brands/youtube.svg" => {
                Some(Cow::Borrowed(include_bytes!("../../../brands/youtube.svg")))
            }
            _ => None,
        })
    }
    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec!["scoria.png".into()])
    }
}

#[cfg(test)]
mod rules_tests {
    use super::*;
    #[test]
    fn source_rules_glyphs_have_visible_standalone_ink() {
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(Assets));
        for name in scoria::rules::editor::editor_spec()["glyphs"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .chain(["arrows", "menu-check"])
        {
            let bytes = Assets.load(&format!("rules/{name}.svg")).unwrap().unwrap();
            let image = renderer.render_single_frame(&bytes, 1.).unwrap();
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0),
                "Source Rules glyph {name} must have visible ink"
            );
        }
        assert!(Assets.load("rules/../../private.svg").unwrap().is_none());
    }
    #[test]
    fn sidebar_and_scroll_assets_have_visible_ink() {
        let renderer = gpui::SvgRenderer::new(std::sync::Arc::new(Assets));
        for name in [
            "sidebar-lock.svg",
            "sidebar-lock-open.svg",
            "sidebar-bolt.svg",
            "sidebar-pin.svg",
            "sidebar-pin-on.svg",
            "sidebar-more.svg",
            "sidebar-ghost.svg",
            "thread-bottom.svg",
            "routine.svg",
        ] {
            let bytes = Assets.load(name).unwrap().unwrap();
            let image = renderer.render_single_frame(&bytes, 1.).unwrap();
            assert!(
                image
                    .as_bytes(0)
                    .unwrap()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|pixel| pixel[3] > 0),
                "asset {name} must have visible ink"
            );
        }
    }
}
