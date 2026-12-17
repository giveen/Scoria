//! Native window/tray/quick-chat controller. GPUI 0.3 has no per-window hide API on Linux.
#[cfg(target_os = "linux")]
mod linux {
    use crate::ui::{
        Scoria,
        quick_panel::{Desktop, QuickShell, Request},
    };
    use anyhow::{Context, Result, bail};
    use gpui::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use scoria::{
        quick_config::{self, Config},
        quick_hotkey::{GlobalShortcut, same_binding},
        tray::{Event, Labels, Tray},
    };
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    };
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ConfigureWindowAux, ConnectionExt, StackMode},
        rust_connection::RustConnection,
    };

    struct Native {
        connection: RustConnection,
        id: u32,
    }
    impl Native {
        fn new(window: &Window) -> Result<Self> {
            let id = match HasWindowHandle::window_handle(window)?.as_raw() {
                RawWindowHandle::Xcb(h) => h.window.get(),
                RawWindowHandle::Xlib(h) => u32::try_from(h.window)?,
                _ => bail!("Native per-window hide/show is unavailable on this display backend"),
            };
            let (connection, _) =
                x11rb::connect(None).context("Connect to the application's X11 display")?;
            connection.get_window_attributes(id)?.reply()?;
            Ok(Self { connection, id })
        }
        fn hide(&self) -> Result<()> {
            self.connection.unmap_window(self.id)?.check()?;
            self.connection.flush()?;
            Ok(())
        }
        fn show(&self) -> Result<()> {
            self.connection.map_window(self.id)?.check()?;
            self.connection
                .configure_window(
                    self.id,
                    &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
                )?
                .check()?;
            self.connection.flush()?;
            Ok(())
        }
    }
    struct QuickWindow {
        handle: WindowHandle<QuickShell>,
        native: Arc<Native>,
        hidden: bool,
        away: Instant,
    }
    impl QuickWindow {
        fn show(&mut self, cx: &mut AsyncApp) -> Result<()> {
            self.native.show()?;
            self.hidden = false;
            self.handle.update(cx, |shell, window, cx| {
                shell.focus(window, cx);
                window.refresh();
            })?;
            Ok(())
        }
        fn hide(&mut self) -> Result<()> {
            self.native.hide()?;
            self.hidden = true;
            self.away = Instant::now();
            Ok(())
        }
    }
    async fn make_quick(desktop: &Rc<RefCell<Desktop>>, cx: &mut AsyncApp) -> Result<QuickWindow> {
        let (factory, config) = {
            let d = desktop.borrow();
            (d.factory.clone(), d.config.clone())
        };
        let area = cx
            .update(|cx| {
                cx.primary_display().map(|display| {
                    let b = display.bounds();
                    quick_config::Area {
                        x: f32::from(b.origin.x).into(),
                        y: f32::from(b.origin.y).into(),
                        width: f32::from(b.size.width).into(),
                        height: f32::from(b.size.height).into(),
                    }
                })
            })
            .unwrap_or(quick_config::Area {
                x: 0.,
                y: 0.,
                width: 1280.,
                height: 840.,
            });
        let bounds = quick_config::box_at(area, &config, 1.);
        let registry = Rc::downgrade(desktop);
        let handle = cx
            .open_window(
                WindowOptions {
                    app_id: Some("scoria-quick".into()),
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(bounds.x as f32), px(bounds.y as f32)),
                        size(px(bounds.width as f32), px(bounds.height as f32)),
                    ))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Scoria Quick Chat".into()),
                        ..Default::default()
                    }),
                    show: false,
                    focus: false,
                    kind: WindowKind::PopUp,
                    window_min_size: Some(size(px(340.), px(380.))),
                    ..Default::default()
                },
                move |window, cx| cx.new(|cx| QuickShell::new(factory, registry, window, cx)),
            )
            .await?;
        let registry = Rc::downgrade(desktop);
        let native = handle.update(cx, |_, window, cx| -> Result<Arc<Native>> {
            let native = Arc::new(Native::new(window)?);
            window.on_window_should_close(cx, move |_, _| {
                if let Some(registry) = registry.upgrade() {
                    registry.borrow_mut().requests.push_back(Request::Hide);
                }
                false
            });
            Ok(native)
        })??;
        desktop.borrow_mut().quick = Some(handle);
        Ok(QuickWindow {
            handle,
            native,
            hidden: true,
            away: Instant::now(),
        })
    }
    fn changed(desktop: &Rc<RefCell<Desktop>>, cx: &mut AsyncApp) {
        let (handle, shortcut) = {
            let d = desktop.borrow();
            (d.main, d.config.shortcut.clone())
        };
        let _ = handle.update(cx, |root, window, cx| {
            root.quick_shortcut_text(shortcut, window, cx);
            cx.notify();
        });
    }
    async fn apply_config(
        desktop: &Rc<RefCell<Desktop>>,
        next: Config,
        hotkey: &mut Option<GlobalShortcut>,
        cx: &mut AsyncApp,
    ) -> Result<()> {
        let (before, profile) = {
            let d = desktop.borrow();
            (d.config.clone(), d.profile.clone())
        };
        let unchanged = before.on
            && next.on
            && hotkey.as_ref().is_some_and(GlobalShortcut::available)
            && same_binding(&before.shortcut, &next.shortcut);
        let (candidate, failed) = if next.on && !unchanged {
            let shortcut = next.shortcut.clone();
            match cx
                .background_executor()
                .spawn(async move { GlobalShortcut::register(&shortcut) })
                .await
            {
                Ok(binding) => (Some(binding), false),
                Err(error) if before.on && before.shortcut != next.shortcut => return Err(error),
                Err(_) => (None, true),
            }
        } else {
            (None, false)
        };
        let save = next.clone();
        cx.background_executor()
            .spawn(async move { save.save(profile) })
            .await?;
        if !unchanged {
            *hotkey = candidate;
        }
        {
            let mut d = desktop.borrow_mut();
            d.config = next;
            d.shortcut_failed = failed;
            d.error = if failed {
                "The desktop refused this shortcut; Quick chat can still be opened from the tray."
                    .into()
            } else {
                String::new()
            };
        }
        changed(desktop, cx);
        Ok(())
    }
    pub fn install(
        view: &Entity<Scoria>,
        window: &mut Window,
        cx: &mut App,
        activation: Arc<std::sync::atomic::AtomicBool>,
    ) {
        let Ok(native) = Native::new(window) else {
            super::install_activation_fallback(window, cx, activation);
            return;
        };
        let native = Arc::new(native);
        let desktop = Desktop::attach(view, window, cx);
        let tray = Rc::new(RefCell::new(None::<Arc<Tray>>));
        let hidden = Rc::new(Cell::new(false));
        let shortcut_ready = Rc::new(Cell::new(false));
        let (root, close_native, close_tray, close_hidden, close_desktop, close_key) = (
            view.clone(),
            native.clone(),
            tray.clone(),
            hidden.clone(),
            desktop.clone(),
            shortcut_ready.clone(),
        );
        window.on_window_should_close(cx, move |_, cx| {
            let (routine, _) = root.read(cx).desktop_tray_policy();
            let quick = close_desktop.borrow().config.on;
            let available = close_key.get()
                || close_tray.borrow().as_ref().is_some_and(|tray| {
                    let state = tray.state();
                    state.registered && state.host_available
                });
            if (routine || quick) && available && close_native.hide().is_ok() {
                close_hidden.set(true);
                false
            } else if close_desktop.borrow().quick.is_some() {
                cx.quit();
                false
            } else {
                true
            }
        });
        let handle = Window::window_handle(window).downcast::<Scoria>().unwrap();
        cx.spawn(async move |cx| {
            let mut current = None::<Arc<Tray>>;
            let mut quick = None::<QuickWindow>;
            let mut hotkey = None::<GlobalShortcut>;
            let mut ticks = 0_u64;
            let mut next_attempt = 0_u64;
            let initial = desktop.borrow().config.clone();
            if initial.on {
                let key = initial.shortcut.clone();
                match cx
                    .background_executor()
                    .spawn(async move { GlobalShortcut::register(&key) })
                    .await
                {
                    Ok(binding) => hotkey = Some(binding),
                    Err(error) => {
                        let mut d = desktop.borrow_mut();
                        d.shortcut_failed = true;
                        d.error = error.to_string();
                    }
                }
                changed(&desktop, cx);
            }
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                ticks = ticks.wrapping_add(1);
                if activation.swap(false, std::sync::atomic::Ordering::AcqRel)
                    && native.show().is_ok()
                {
                    hidden.set(false);
                    let _ = handle.update(cx, |_, window, cx| {
                        cx.activate(true);
                        window.activate_window();
                        window.refresh();
                    });
                }
                let Ok((routine, language)) =
                    handle.read_with(cx, |root, _| root.desktop_tray_policy())
                else {
                    break;
                };
                let on = desktop.borrow().config.on;
                let stay = routine || on;
                shortcut_ready.set(hotkey.as_ref().is_some_and(GlobalShortcut::available));
                if hotkey.as_ref().is_some_and(GlobalShortcut::triggered) {
                    desktop.borrow_mut().requests.push_back(Request::Toggle);
                }
                if current.is_none() && stay && ticks >= next_attempt {
                    let labels = Labels::for_locale(&language);
                    let result = cx
                        .background_executor()
                        .spawn(async move { Tray::new(labels, on).map(Arc::new) })
                        .await;
                    match result {
                        Ok(created) => {
                            *tray.borrow_mut() = Some(created.clone());
                            current = Some(created);
                        }
                        Err(_) => next_attempt = ticks + 125,
                    }
                }
                if let Some(service) = current.clone() {
                    if ticks.is_multiple_of(50) {
                        let service = service.clone();
                        let labels = Labels::for_locale(&language);
                        cx.background_executor()
                            .spawn(async move {
                                let _ = service.update(labels, on);
                                service.reconcile()
                            })
                            .await;
                    }
                    let state = service.state();
                    if hidden.get()
                        && (!state.registered || !state.host_available)
                        && !shortcut_ready.get()
                        && native.show().is_ok()
                    {
                        hidden.set(false);
                        let _ = handle.update(cx, |_, window, _| {
                            window.activate_window();
                            window.refresh();
                        });
                    }
                    while let Some(event) = service.next_event() {
                        match event {
                            Event::OpenMain => {
                                if native.show().is_ok() {
                                    hidden.set(false);
                                    let _ = handle.update(cx, |_, window, _| {
                                        window.activate_window();
                                        window.refresh();
                                    });
                                }
                            }
                            Event::OpenQuick => {
                                desktop.borrow_mut().requests.push_back(Request::Show)
                            }
                            Event::Quit => {
                                cx.update(|cx| cx.quit());
                                return;
                            }
                        }
                    }
                    if !stay && !hidden.get() {
                        *tray.borrow_mut() = None;
                        current = None;
                    }
                }
                let requests: Vec<_> = desktop.borrow_mut().requests.drain(..).collect();
                for request in requests {
                    let result: Result<()> = async {
                        match request {
                            Request::Show | Request::Toggle => {
                                if !desktop.borrow().config.on {
                                    bail!("Quick chat is switched off.");
                                }
                                let toggle = matches!(request, Request::Toggle);
                                if quick.is_none() {
                                    quick = Some(make_quick(&desktop, cx).await?);
                                }
                                let q = quick.as_mut().unwrap();
                                if toggle && !q.hidden {
                                    q.hide()?;
                                } else {
                                    q.show(cx)?;
                                }
                            }
                            Request::Hide => {
                                if let Some(q) = &mut quick {
                                    q.hide()?;
                                }
                            }
                            Request::Renew => {
                                if let Some(q) = &quick {
                                    q.handle.update(cx, |shell, window, cx| {
                                        shell.renew(window, cx)
                                    })??;
                                }
                            }
                            Request::Expand => {
                                handle.update(cx, |root, _, _| root.quick_prepare_accept())??;
                                if let Some(q) = &mut quick
                                    && let Some(id) =
                                        q.handle.update(cx, |shell, window, cx| {
                                            shell.expand_id(window, cx)
                                        })??
                                {
                                    handle.update(cx, |root, window, cx| {
                                        root.quick_open_id(id, window, cx)
                                    })??;
                                    q.hide()?;
                                    native.show()?;
                                    hidden.set(false);
                                    handle.update(cx, |_, window, _| {
                                        window.activate_window();
                                        window.refresh();
                                    })?;
                                }
                            }
                            Request::Settings(page) => {
                                if let Some(q) = &mut quick {
                                    q.hide()?;
                                }
                                native.show()?;
                                hidden.set(false);
                                handle.update(cx, |root, window, cx| {
                                    root.quick_open_settings(page, cx);
                                    window.activate_window();
                                    window.refresh();
                                })?;
                            }
                            Request::Enabled(on) => {
                                let mut next = desktop.borrow().config.clone();
                                next.on = on;
                                apply_config(&desktop, next, &mut hotkey, cx).await?;
                                if !on && let Some(q) = &mut quick {
                                    q.handle.read_with(cx, |shell, cx| shell.cancel_all(cx))?;
                                    q.hide()?;
                                }
                            }
                            Request::Shortcut(shortcut) => {
                                anyhow::ensure!(
                                    quick_config::valid_shortcut(&shortcut),
                                    "Use a valid shortcut, such as Alt+Space or Ctrl+Shift+K."
                                );
                                let mut next = desktop.borrow().config.clone();
                                next.shortcut = shortcut;
                                apply_config(&desktop, next, &mut hotkey, cx).await?;
                            }
                        }
                        Ok(())
                    }
                    .await;
                    if let Err(error) = result {
                        desktop.borrow_mut().error = error.to_string();
                        changed(&desktop, cx);
                    }
                }
                if let Some(q) = &quick {
                    let _ = q.handle.update(cx, |shell, _, cx| shell.prune(cx));
                }
                if !desktop.borrow().config.on
                    && quick.as_ref().is_some_and(|q| {
                        q.handle
                            .read_with(cx, |shell, cx| !shell.busy(cx))
                            .unwrap_or(true)
                    })
                    && let Some(q) = quick.take()
                {
                    let _ = q.handle.update(cx, |_, window, _| window.remove_window());
                    desktop.borrow_mut().quick = None;
                    desktop.borrow_mut().selected = None;
                }
            }
        })
        .detach();
    }
}
#[cfg(target_os = "linux")]
pub use linux::install;
#[cfg(not(target_os = "linux"))]
pub fn install(
    _: &gpui::Entity<crate::ui::Scoria>,
    window: &mut gpui::Window,
    cx: &mut gpui::App,
    activation: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    install_activation_fallback(window, cx, activation);
}

fn install_activation_fallback(
    window: &mut gpui::Window,
    cx: &mut gpui::App,
    activation: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let handle = gpui::Window::window_handle(window)
        .downcast::<crate::ui::Scoria>()
        .unwrap();
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            if handle.read_with(cx, |_, _| ()).is_err() {
                break;
            }
            if activation.swap(false, std::sync::atomic::Ordering::AcqRel) {
                let _ = handle.update(cx, |_, window, cx| {
                    cx.activate(true);
                    window.activate_window();
                    window.refresh();
                });
            }
        }
    })
    .detach();
}
