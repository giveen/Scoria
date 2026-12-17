//! X11 window visibility bridge until GPUI exposes per-window hide/show on Linux.
//! `App::hide` is a no-op in GPUI 0.3 Linux. Never veto a close without a usable tray host.
#[cfg(target_os = "linux")]
mod linux {
    use crate::ui::Scoria;
    use anyhow::{Context, Result, bail};
    use gpui::*;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use scoria::tray::{Event, Labels, Tray};
    use std::{
        cell::{Cell, RefCell},
        rc::Rc,
        sync::Arc,
        time::Duration,
    };
    use x11rb::{
        connection::Connection,
        protocol::xproto::{ConfigureWindowAux, ConnectionExt, StackMode},
        rust_connection::RustConnection,
    };

    struct X11Window {
        connection: RustConnection,
        id: u32,
    }
    impl X11Window {
        fn new(window: &Window) -> Result<Self> {
            let raw = HasWindowHandle::window_handle(window)?.as_raw();
            let id = match raw {
                RawWindowHandle::Xcb(handle) => handle.window.get(),
                RawWindowHandle::Xlib(handle) => u32::try_from(handle.window)?,
                _ => bail!("Per-window hide/show is not available for this GPUI display backend"),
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

    pub fn install(view: &Entity<Scoria>, window: &Window, cx: &mut App) {
        let Ok(native) = X11Window::new(window) else {
            // Wayland has no equivalent exposed by GPUI yet. Keep normal close semantics there.
            return;
        };
        let native = Arc::new(native);
        let tray = Rc::new(RefCell::new(None::<Arc<Tray>>));
        let hidden = Rc::new(Cell::new(false));
        let root = view.clone();
        let close_native = native.clone();
        let close_tray = tray.clone();
        let close_hidden = hidden.clone();
        window.on_window_should_close(cx, move |_, cx| {
            let (stay, _) = root.read(cx).desktop_tray_policy();
            let available = close_tray.borrow().as_ref().is_some_and(|tray| {
                let state = tray.state();
                state.registered && state.host_available
            });
            if stay && available && close_native.hide().is_ok() {
                close_hidden.set(true);
                false
            } else {
                true
            }
        });
        let handle = window.window_handle().downcast::<Scoria>().unwrap();
        cx.spawn(async move |cx| {
            let mut current = None::<Arc<Tray>>;
            let mut ticks = 0_u64;
            let mut next_attempt = 0_u64;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let Ok((stay, language)) =
                    handle.read_with(cx, |root, _| root.desktop_tray_policy())
                else {
                    break;
                };
                ticks = ticks.wrapping_add(1);
                if current.is_none() && stay && ticks >= next_attempt {
                    let labels = Labels::for_locale(&language);
                    let result = cx
                        .background_executor()
                        .spawn(async move { Tray::new(labels, false).map(Arc::new) })
                        .await;
                    match result {
                        Ok(created) => {
                            *tray.borrow_mut() = Some(created.clone());
                            current = Some(created);
                        }
                        Err(_) => next_attempt = ticks + 25,
                    }
                }
                let Some(service) = current.clone() else {
                    continue;
                };
                if ticks.is_multiple_of(10) {
                    let service = service.clone();
                    let labels = Labels::for_locale(&language);
                    cx.background_executor()
                        .spawn(async move {
                            let _ = service.update(labels, false);
                            service.reconcile()
                        })
                        .await;
                }
                let state = service.state();
                // Losing a tray host must never strand a live hidden window without an Open action.
                if hidden.get()
                    && (!state.registered || !state.host_available)
                    && native.show().is_ok()
                {
                    hidden.set(false);
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                }
                while let Some(event) = service.next_event() {
                    match event {
                        Event::OpenMain => {
                            if native.show().is_ok() {
                                hidden.set(false);
                                let _ = handle.update(cx, |_, window, _| window.activate_window());
                            }
                        }
                        Event::Quit => {
                            cx.update(|cx| cx.quit());
                            return;
                        }
                        Event::OpenQuick => {} // Hidden/disabled until a real quick window owns its conversation.
                    }
                }
                if !stay && !hidden.get() {
                    *tray.borrow_mut() = None;
                    current = None;
                }
            }
        })
        .detach();
    }
}

#[cfg(target_os = "linux")]
pub use linux::install;
#[cfg(not(target_os = "linux"))]
pub fn install(_: &gpui::Entity<crate::ui::Scoria>, _: &gpui::Window, _: &mut gpui::App) {}
