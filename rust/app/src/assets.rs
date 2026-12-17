use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(match path {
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
            "fork.svg" => Some(Cow::Borrowed(include_bytes!("../../assets/fork.svg"))),
            _ => None,
        })
    }
    fn list(&self, _path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(vec!["scoria.png".into()])
    }
}
