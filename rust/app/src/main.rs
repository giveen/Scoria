mod assets;
#[cfg(target_os = "windows")]
mod caption;
#[cfg(target_os = "windows")]
mod caption_ui;
mod input;
mod markdown;
mod native_window;
mod preferences;
mod rule_app;
mod size_native;
mod size_ui;
mod theme;
mod ui;

use gpui::{prelude::*, *};
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    if scoria::awake::windows::helper_entry()? {
        return Ok(());
    }
    env_logger::init();
    let mut args = std::env::args().skip(1);
    let mut profile = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("scoria-gpui");
    let mut screen = None;
    let mut theme = None;
    let mut fixture = false;
    let mut explicit_profile = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--profile" => {
                explicit_profile = true;
                profile = PathBuf::from(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("--profile requires a path"))?,
                )
            }
            "--screen" => {
                screen = Some(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("--screen requires a name"))?,
                )
            }
            "--theme" => {
                let value = args
                    .next()
                    .ok_or_else(|| anyhow::anyhow!("--theme requires a theme"))?;
                if !["basalt", "dark", "light", "system"].contains(&value.as_str()) {
                    anyhow::bail!("Unknown theme: {value}");
                }
                theme = Some(value);
            }
            "--fixture" => fixture = true,
            "--help" | "-h" => {
                println!(
                    "Scoria GPUI\n\n--profile PATH  Isolated native profile\n--theme THEME   basalt, dark, light, system\n--screen NAME   Initial settings-SECTION\n--fixture       Disposable visual test conversation"
                );
                return Ok(());
            }
            _ => anyhow::bail!("Unknown argument: {arg}"),
        }
    }
    if fixture && !explicit_profile {
        anyhow::bail!("--fixture requires an explicit disposable --profile path");
    }
    if !explicit_profile && let Some(home) = dirs::home_dir() {
        let _ = scoria::migration::migrate_openghost_home(&home);
    }
    std::fs::create_dir_all(&profile)?;
    profile = profile.canonicalize()?;
    let rules = rule_app::RuleApp::new(
        rule_app::home(&profile, explicit_profile, dirs::home_dir())?,
        profile.clone(),
    )?;
    let instance = match scoria::instance::Instance::acquire(&profile)? {
        scoria::instance::Launch::Primary(instance) => instance,
        scoria::instance::Launch::Activated => return Ok(()),
    };
    let activation = instance.activation();
    let reopen = activation.clone();
    let application = gpui_platform::application().with_assets(assets::Assets);
    application.on_reopen(move |_| reopen.store(true, std::sync::atomic::Ordering::Release));
    application.run(move |cx| {
        cx.set_app_identity("com.scoria.app", "Scoria");
        input::init(cx);
        size_ui::init(profile.clone(), cx);
        cx.set_global(rules);
        cx.on_action(|_: &ui::Quit, cx| cx.quit());
        cx.on_app_quit(|cx| {
            let browsers = scoria::browser::prepare_shutdown();
            let mcp = scoria::mcp::manager::prepare_shutdown();
            let basalt = scoria::basalt::prepare_shutdown();
            let rules = cx.global::<rule_app::RuleApp>().runtime.clone();
            rules.begin_shutdown();
            cx.background_executor().spawn(async move {
                if let Err(error) = rules.shutdown_blocking() {
                    eprintln!("Rules shutdown failed: {error}");
                }
                scoria::commands::shutdown();
                browsers.finish();
                mcp.finish();
                basalt.finish();
                scoria::copilot::shutdown();
            })
        })
        .detach();
        cx.bind_keys([
            KeyBinding::new("ctrl-=", ui::SizeLarger, None),
            KeyBinding::new("ctrl-+", ui::SizeLarger, None),
            KeyBinding::new("ctrl-shift-=", ui::SizeLarger, None),
            KeyBinding::new("ctrl--", ui::SizeSmaller, None),
            KeyBinding::new("ctrl-0", ui::SizeAuto, None),
            KeyBinding::new("cmd-=", ui::SizeLarger, None),
            KeyBinding::new("cmd-+", ui::SizeLarger, None),
            KeyBinding::new("cmd-shift-=", ui::SizeLarger, None),
            KeyBinding::new("cmd--", ui::SizeSmaller, None),
            KeyBinding::new("cmd-0", ui::SizeAuto, None),
            KeyBinding::new("ctrl-n", ui::NewChat, Some("Scoria")),
            KeyBinding::new("ctrl-k", ui::Search, Some("Scoria")),
            KeyBinding::new("ctrl-,", ui::Settings, Some("Scoria")),
            KeyBinding::new("cmd-n", ui::NewChat, Some("Scoria")),
            KeyBinding::new("cmd-k", ui::Search, Some("Scoria")),
            KeyBinding::new("cmd-,", ui::Settings, Some("Scoria")),
            KeyBinding::new("escape", ui::Dismiss, Some("Scoria")),
            KeyBinding::new("ctrl-q", ui::Quit, None),
            KeyBinding::new("cmd-q", ui::Quit, None),
            KeyBinding::new("tab", ui::FocusNext, None),
            KeyBinding::new("shift-tab", ui::FocusPrevious, None),
        ]);
        let bounds = size_ui::initial(cx);
        cx.open_window(
            WindowOptions {
                app_id: Some("scoria".into()),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Scoria GPUI".into()),
                    appears_transparent: cfg!(target_os = "windows"),
                    ..Default::default()
                }),
                // Dynamic source minima are installed by the Size controller.
                window_min_size: Some(size(px(1.), px(1.))),
                ..Default::default()
            },
            move |window, cx| {
                size_ui::attach(window);
                let root =
                    cx.new(|cx| ui::Scoria::new(profile, screen, theme, fixture, window, cx));
                root.update(cx, |root, cx| {
                    root.restore_initial_draft(window, cx);
                    root.focus_main(window, cx);
                });
                native_window::install(&root, window, cx, activation);
                root
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    drop(instance);
    Ok(())
}
