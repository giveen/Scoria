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
        time::{Duration, SystemTime},
    };
    use x11rb::{
        connection::Connection,
        protocol::{
            randr::ConnectionExt as _,
            xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt, KeyButMask, StackMode},
        },
        rust_connection::RustConnection,
    };

    struct Native {
        connection: RustConnection,
        id: u32,
        root: u32,
    }
    fn logical(area: quick_config::Area, scale: f64) -> Bounds<Pixels> {
        Bounds::new(
            point(px((area.x / scale) as f32), px((area.y / scale) as f32)),
            size(
                px((area.width / scale) as f32),
                px((area.height / scale) as f32),
            ),
        )
    }
    pub(super) fn work_area(window: &Window) -> Result<Bounds<Pixels>> {
        let native = Native::new(window)?;
        let bounds = native.bounds()?;
        let monitors = native
            .connection
            .randr_get_monitors(native.root, true)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        let selected = monitors
            .into_iter()
            .flat_map(|reply| reply.monitors)
            .max_by_key(|monitor| {
                let width = (bounds.x + bounds.width)
                    .min(f64::from(monitor.x) + f64::from(monitor.width))
                    - bounds.x.max(f64::from(monitor.x));
                let height = (bounds.y + bounds.height)
                    .min(f64::from(monitor.y) + f64::from(monitor.height))
                    - bounds.y.max(f64::from(monitor.y));
                (width.max(0.) * height.max(0.)) as u64
            })
            .filter(|m| {
                bounds.x < f64::from(m.x) + f64::from(m.width)
                    && bounds.x + bounds.width > f64::from(m.x)
                    && bounds.y < f64::from(m.y) + f64::from(m.height)
                    && bounds.y + bounds.height > f64::from(m.y)
            });
        let (x, y) = selected
            .map(|m| {
                (
                    f64::from(m.x) + f64::from(m.width) / 2.,
                    f64::from(m.y) + f64::from(m.height) / 2.,
                )
            })
            .unwrap_or((bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.));
        Ok(logical(
            native.area(x, y)?,
            f64::from(window.scale_factor()),
        ))
    }
    pub(super) fn initial_area(display: Bounds<Pixels>) -> Result<Bounds<Pixels>> {
        let (connection, index) = RustConnection::connect(None)?;
        let root = connection.setup().roots[index].root;
        let physical = connection.get_geometry(root)?.reply()?;
        let scale = (f64::from(physical.width) / f64::from(display.size.width)).max(0.01);
        let monitors = connection
            .randr_get_monitors(root, true)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        let primary = monitors.as_ref().and_then(|reply| {
            reply
                .monitors
                .iter()
                .find(|m| m.primary)
                .or_else(|| reply.monitors.first())
        });
        let (x, y) = primary
            .map(|m| {
                (
                    f64::from(m.x) + f64::from(m.width) / 2.,
                    f64::from(m.y) + f64::from(m.height) / 2.,
                )
            })
            .unwrap_or((
                f64::from(physical.width) / 2.,
                f64::from(physical.height) / 2.,
            ));
        let native = Native {
            connection,
            id: root,
            root,
        };
        Ok(logical(native.area(x, y)?, scale))
    }
    pub(super) fn size_window(
        window: &Window,
        minimum: scoria::app_size::Room,
        bounds: Option<scoria::app_size::Rect>,
    ) -> Result<()> {
        let native = Native::new(window)?;
        let scale = f64::from(window.scale_factor());
        let mut hints =
            x11rb::properties::WmSizeHints::get_normal_hints(&native.connection, native.id)?
                .reply()?
                .unwrap_or_default();
        hints.min_size = Some((
            (minimum.width * scale).round() as i32,
            (minimum.height * scale).round() as i32,
        ));
        hints
            .set_normal_hints(&native.connection, native.id)?
            .check()?;
        if let Some(bounds) = bounds {
            native.configure(scoria::quick_config::Area {
                x: bounds.x * scale,
                y: bounds.y * scale,
                width: bounds.width * scale,
                height: bounds.height * scale,
            })?;
        }
        native.connection.flush()?;
        Ok(())
    }
    pub(super) fn photo_placement(window: &Window) -> Result<super::PhotoPlacement> {
        let native = Native::new(window)?;
        let owner = native.bounds()?;
        Ok(super::PhotoPlacement {
            area: native.area(owner.x + owner.width / 2., owner.y + owner.height / 2.)?,
            owner,
            scale: f64::from(window.scale_factor()),
            zoom: 1.,
            parent: Some(native.id),
        })
    }
    pub(super) fn photo_window(
        window: &Window,
        bounds: quick_config::Area,
        parent: Option<u32>,
        show: bool,
    ) -> Result<()> {
        use x11rb::{protocol::xproto::PropMode, wrapper::ConnectionExt as _};
        let native = Native::new(window)?;
        if let Some(parent) = parent {
            native
                .connection
                .change_property32(
                    PropMode::REPLACE,
                    native.id,
                    AtomEnum::WM_TRANSIENT_FOR,
                    AtomEnum::WINDOW,
                    &[parent],
                )?
                .check()?;
        }
        native.configure_fixed(bounds)?;
        if show { native.show() } else { native.hide() }
    }
    pub(super) fn photo_privacy(window: &Window) -> Result<super::PhotoPrivacy> {
        let native = Native::new(window)?;
        Ok(super::PhotoPrivacy(Box::new(move || {
            let _ = native.hide();
        })))
    }
    pub(super) fn activate_photo_owner(window: &Window) -> Result<()> {
        Native::new(window)?.show()
    }
    impl Native {
        fn new(window: &Window) -> Result<Self> {
            let id = match HasWindowHandle::window_handle(window)?.as_raw() {
                RawWindowHandle::Xcb(h) => h.window.get(),
                RawWindowHandle::Xlib(h) => u32::try_from(h.window)?,
                _ => bail!("Native per-window hide/show is unavailable on this display backend"),
            };
            let (connection, screen) =
                x11rb::connect(None).context("Connect to the application's X11 display")?;
            connection.get_window_attributes(id)?.reply()?;
            let root = connection.setup().roots[screen].root;
            Ok(Self {
                connection,
                id,
                root,
            })
        }
        fn bounds(&self) -> Result<quick_config::Area> {
            let b = self.connection.get_geometry(self.id)?.reply()?;
            let at = self
                .connection
                .translate_coordinates(self.id, self.root, 0, 0)?
                .reply()?;
            Ok(quick_config::Area {
                x: at.dst_x.into(),
                y: at.dst_y.into(),
                width: b.width.into(),
                height: b.height.into(),
            })
        }
        fn configure(&self, bounds: quick_config::Area) -> Result<()> {
            self.connection
                .configure_window(
                    self.id,
                    &ConfigureWindowAux::new()
                        .x(bounds.x.round() as i32)
                        .y(bounds.y.round() as i32)
                        .width(bounds.width.round().max(1.) as u32)
                        .height(bounds.height.round().max(1.) as u32),
                )?
                .check()?;
            self.connection.flush()?;
            Ok(())
        }
        fn configure_fixed(&self, bounds: quick_config::Area) -> Result<()> {
            // Quick/photo own their resize UI; update native fixed-size hints
            // before each programmatic request so a WM does not retain old maxima.
            let mut hints =
                x11rb::properties::WmSizeHints::get_normal_hints(&self.connection, self.id)?
                    .reply()?
                    .unwrap_or_default();
            let size = (bounds.width.round() as i32, bounds.height.round() as i32);
            hints.min_size = Some(size);
            hints.max_size = Some(size);
            hints.set_normal_hints(&self.connection, self.id)?.check()?;
            self.configure(bounds)
        }
        fn pointer(&self) -> Result<(f64, f64, bool)> {
            let pointer = self.connection.query_pointer(self.root)?.reply()?;
            Ok((
                pointer.root_x.into(),
                pointer.root_y.into(),
                pointer.mask.contains(KeyButMask::BUTTON1),
            ))
        }
        fn area(&self, x: f64, y: f64) -> Result<quick_config::Area> {
            let root = self.connection.get_geometry(self.root)?.reply()?;
            let fallback = quick_config::Area {
                x: 0.,
                y: 0.,
                width: root.width.into(),
                height: root.height.into(),
            };
            let monitors = self
                .connection
                .randr_get_monitors(self.root, true)
                .ok()
                .and_then(|cookie| cookie.reply().ok());
            let distance = |a: &quick_config::Area| {
                (x - x.clamp(a.x, a.x + a.width)).powi(2)
                    + (y - y.clamp(a.y, a.y + a.height)).powi(2)
            };
            let mut area = monitors
                .into_iter()
                .flat_map(|r| r.monitors)
                .map(|m| quick_config::Area {
                    x: m.x.into(),
                    y: m.y.into(),
                    width: m.width.into(),
                    height: m.height.into(),
                })
                .filter(|a| a.width > 0. && a.height > 0.)
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
                .unwrap_or(fallback);
            let property = |name: &[u8]| -> Result<Vec<u32>> {
                let atom = self.connection.intern_atom(true, name)?.reply()?.atom;
                if atom == 0 {
                    return Ok(Vec::new());
                }
                Ok(self
                    .connection
                    .get_property(false, self.root, atom, AtomEnum::CARDINAL, 0, u32::MAX)?
                    .reply()?
                    .value32()
                    .map(|values| values.collect())
                    .unwrap_or_default())
            };
            let desktop = property(b"_NET_CURRENT_DESKTOP")
                .ok()
                .and_then(|v| v.first().copied())
                .unwrap_or_default() as usize;
            if let Ok(work) = property(b"_NET_WORKAREA")
                && let Some(work) =
                    work.get(desktop.saturating_mul(4)..desktop.saturating_mul(4).saturating_add(4))
            {
                let left = area.x.max(f64::from(work[0] as i32));
                let top = area.y.max(f64::from(work[1] as i32));
                let right =
                    (area.x + area.width).min(f64::from(work[0] as i32) + f64::from(work[2]));
                let bottom =
                    (area.y + area.height).min(f64::from(work[1] as i32) + f64::from(work[3]));
                if right > left && bottom > top {
                    area = quick_config::Area {
                        x: left,
                        y: top,
                        width: right - left,
                        height: bottom - top,
                    };
                }
            }
            Ok(area)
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
            self.connection
                .set_input_focus(
                    x11rb::protocol::xproto::InputFocus::PARENT,
                    self.id,
                    x11rb::CURRENT_TIME,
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
        away: SystemTime,
        held: Option<Held>,
        scale: f64,
        device_scale: f64,
    }
    #[derive(Clone, Copy)]
    struct Held {
        bounds: quick_config::Area,
        x: f64,
        y: f64,
        resize: bool,
    }
    impl QuickWindow {
        fn geometry(
            &mut self,
            resize: bool,
            reset: bool,
            at: (f64, f64),
            config: &Config,
        ) -> Result<Option<Config>> {
            let bounds = self.native.bounds()?;
            if reset {
                self.held = None;
                let area = self
                    .native
                    .area(bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.)?;
                let mut next = config.clone();
                if resize {
                    (next.fx, next.fy) = quick_config::spot_of(area, bounds);
                    next.width = 380.;
                    next.height = 540.;
                } else {
                    next.fx = 0.5;
                    next.fy = 0.46;
                }
                self.native
                    .configure_fixed(quick_config::box_at(area, &next, self.scale))?;
                return Ok(Some(next));
            }
            self.held = Some(Held {
                bounds,
                x: bounds.x + at.0 * self.device_scale,
                y: bounds.y + at.1 * self.device_scale,
                resize,
            });
            Ok(None)
        }
        fn geometry_tick(&mut self, config: &Config) -> Result<Option<Config>> {
            let Some(held) = self.held else {
                return Ok(None);
            };
            let (x, y, down) = self.native.pointer()?;
            let area = self.native.area(x, y)?;
            let mut bounds = held.bounds;
            if held.resize {
                let (width, height) = quick_config::card_for(
                    area,
                    bounds,
                    (held.bounds.width + x - held.x) / self.scale,
                    (held.bounds.height + y - held.y) / self.scale,
                    self.scale,
                );
                bounds.width = width * self.scale;
                bounds.height = height * self.scale;
            } else {
                bounds.x = ((held.bounds.x + x - held.x)
                    .max(area.x)
                    .min((area.x + area.width - bounds.width).max(area.x))
                    + 0.5)
                    .floor();
                bounds.y = ((held.bounds.y + y - held.y)
                    .max(area.y)
                    .min((area.y + area.height - bounds.height).max(area.y))
                    + 0.5)
                    .floor();
            }
            self.native.configure_fixed(bounds)?;
            if !down {
                self.held = None;
                let mut next = config.clone();
                (next.fx, next.fy) = quick_config::spot_of(area, bounds);
                next.width = (bounds.width / self.scale).round();
                next.height = (bounds.height / self.scale).round();
                return Ok(Some(next));
            }
            Ok(None)
        }
        fn refit(&mut self, config: &Config, cx: &mut AsyncApp, position: bool) -> Result<()> {
            if self.held.is_some() {
                return Ok(());
            }
            let (device, choice) = self.handle.update(cx, |_, window, cx| {
                (f64::from(window.scale_factor()), crate::size_ui::choice(cx))
            })?;
            let bounds = self.native.bounds()?;
            let (x, y) = if position {
                let (x, y, _) = self.native.pointer()?;
                (x, y)
            } else {
                (bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.)
            };
            let area = self.native.area(x, y)?;
            let zoom = choice.zoom(scoria::app_size::Room {
                width: area.width / device,
                height: area.height / device,
            });
            let scale = device * zoom;
            if position || (scale - self.scale).abs() > 0.001 {
                self.handle.update(cx, |_, window, _| {
                    size_window(
                        window,
                        scoria::app_size::Room {
                            width: 340. * zoom,
                            height: 380. * zoom,
                        },
                        None,
                    )
                })??;
                self.native
                    .configure_fixed(quick_config::box_at(area, config, scale))?;
                self.handle.update(cx, |_, window, _| window.refresh())?;
            }
            self.device_scale = device;
            self.scale = scale;
            Ok(())
        }
        fn show(&mut self, config: &Config, cx: &mut AsyncApp) -> Result<()> {
            self.refit(config, cx, self.hidden)?;
            let away_ms = if self.hidden {
                self.away.elapsed().unwrap_or_default().as_millis()
            } else {
                0
            };
            self.handle
                .update(cx, |shell, window, cx| shell.shown(away_ms, window, cx))??;
            self.native.show()?;
            self.hidden = false;
            self.handle.update(cx, |shell, window, cx| {
                shell.visible(cx);
                shell.focus(window, cx);
                window.refresh();
            })?;
            Ok(())
        }
        fn hide(&mut self, cx: &mut AsyncApp) -> Result<()> {
            self.native.hide()?;
            self.handle
                .update(cx, |shell, _, cx| shell.set_hidden(true, cx))?;
            self.hidden = true;
            self.away = SystemTime::now();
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
        let zoom = cx.update(|cx| {
            crate::size_ui::choice(cx).zoom(scoria::app_size::Room {
                width: area.width,
                height: area.height,
            })
        });
        let bounds = quick_config::box_at(area, &config, zoom);
        let registry = Rc::downgrade(desktop);
        let created = Rc::new(RefCell::new(None));
        let created_window = created.clone();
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
                    is_resizable: false,
                    window_min_size: Some(size(px(1.), px(1.))),
                    ..Default::default()
                },
                move |window, cx| {
                    crate::size_ui::attach(window);
                    // GPUI maps X11 windows before building their root, even with show:false.
                    // Keep the new window inaccessible until its chat and controller exist.
                    *created_window.borrow_mut() = Some(
                        Native::new(window)
                            .and_then(|native| {
                                native.hide()?;
                                Ok((Arc::new(native), f64::from(window.scale_factor())))
                            })
                            .map_err(|error| error.to_string()),
                    );
                    cx.new(|cx| QuickShell::new(factory, registry, window, cx))
                },
            )
            .await?;
        let registry = Rc::downgrade(desktop);
        let outcome = created
            .borrow_mut()
            .take()
            .context("The quick window controller was not created")?
            .map_err(anyhow::Error::msg);
        let (native, scale) = match outcome {
            Ok(native) => native,
            Err(error) => {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
                return Err(error);
            }
        };
        handle.update(cx, |_, window, cx| {
            window.on_window_should_close(cx, move |_, _| {
                if let Some(registry) = registry.upgrade() {
                    registry.borrow_mut().requests.push_back(Request::Hide);
                }
                false
            });
        })?;
        desktop.borrow_mut().quick = Some(handle);
        Ok(QuickWindow {
            handle,
            native,
            hidden: true,
            away: SystemTime::now(),
            held: None,
            device_scale: scale,
            scale: scale * zoom,
        })
    }
    async fn save_geometry(
        desktop: &Rc<RefCell<Desktop>>,
        next: Config,
        cx: &mut AsyncApp,
    ) -> Result<()> {
        let profile = desktop.borrow().profile.clone();
        let saved = next.clone();
        cx.background_executor()
            .spawn(async move { saved.save(profile) })
            .await?;
        desktop.borrow_mut().config = next;
        Ok(())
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
            root.update(cx, |root, cx| root.close_window_photos(false, cx));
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
            let mut recording = false;
            let mut ticks = 0_u64;
            let mut next_attempt = 0_u64;
            let mut policy = (false, String::new());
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
                if ticks == 1 || ticks.is_multiple_of(25) {
                    let _ =
                        handle.update(cx, |_, window, cx| crate::size_ui::refresh_area(window, cx));
                    match handle.read_with(cx, |root, _| root.desktop_tray_policy()) {
                        Ok(next) => policy = next,
                        Err(_) => break,
                    }
                } else if handle.read_with(cx, |_, _| ()).is_err() {
                    break;
                }
                let (routine, language) = policy.clone();
                let on = desktop.borrow().config.on;
                let stay = routine || on;
                shortcut_ready.set(hotkey.as_ref().is_some_and(GlobalShortcut::available));
                if !recording && hotkey.as_ref().is_some_and(GlobalShortcut::triggered) {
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
                if let Some(q) = &mut quick {
                    let config = desktop.borrow().config.clone();
                    if ticks.is_multiple_of(25) {
                        let _ = q.refit(&config, cx, false);
                    }
                    match q.geometry_tick(&config) {
                        Ok(Some(next)) => {
                            if let Err(error) = save_geometry(&desktop, next, cx).await {
                                desktop.borrow_mut().error = error.to_string();
                                changed(&desktop, cx);
                            }
                        }
                        Err(error) => {
                            q.held = None;
                            desktop.borrow_mut().error = error.to_string();
                            changed(&desktop, cx);
                        }
                        _ => {}
                    }
                }
                for request in requests {
                    let result: Result<()> = async {
                        match request {
                            Request::Geometry { resize, reset, at } => {
                                let config = desktop.borrow().config.clone();
                                if let Some(q) = &mut quick
                                    && let Some(next) = q.geometry(resize, reset, at, &config)?
                                {
                                    save_geometry(&desktop, next, cx).await?;
                                }
                            }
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
                                    q.hide(cx)?;
                                } else {
                                    let config = desktop.borrow().config.clone();
                                    q.show(&config, cx)?;
                                }
                            }
                            Request::Hide => {
                                if let Some(q) = &mut quick {
                                    q.hide(cx)?;
                                }
                            }
                            Request::Renew => {
                                if let Some(q) = &quick {
                                    q.handle.update(cx, |shell, window, cx| {
                                        shell.renew(window, cx)
                                    })??;
                                }
                            }
                            Request::Delete => {
                                if let Some(q) = &quick {
                                    q.handle.update(cx, |shell, _, cx| shell.delete(cx))??;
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
                                    q.hide(cx)?;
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
                                    q.hide(cx)?;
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
                                    q.hide(cx)?;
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
                            Request::Record(on) => {
                                recording = on;
                                if on {
                                    hotkey = None;
                                } else if desktop.borrow().config.on {
                                    let shortcut = desktop.borrow().config.shortcut.clone();
                                    let result = cx
                                        .background_executor()
                                        .spawn(async move { GlobalShortcut::register(&shortcut) })
                                        .await;
                                    match result {
                                        Ok(binding) => {
                                            hotkey = Some(binding);
                                            desktop.borrow_mut().shortcut_failed = false;
                                        }
                                        Err(error) => {
                                            desktop.borrow_mut().shortcut_failed = true;
                                            desktop.borrow_mut().error = error.to_string();
                                        }
                                    }
                                }
                                changed(&desktop, cx);
                            }
                        }
                        Ok(())
                    }
                    .await;
                    if let Err(error) = result {
                        desktop.borrow_mut().error = error.to_string();
                        if let Some(q) = &quick {
                            let _ = q.handle.update(cx, |shell, _, cx| {
                                shell.report_error(error.to_string(), cx);
                            });
                        }
                        changed(&desktop, cx);
                    }
                }
                if let Some(q) = &quick {
                    let result = q.handle.update(cx, |shell, window, cx| {
                        shell.prune(cx);
                        shell.finish_delete(window, cx)
                    });
                    if let Ok(Err(error)) = result {
                        desktop.borrow_mut().error = error.to_string();
                        let _ = q
                            .handle
                            .update(cx, |shell, _, cx| shell.report_error(error.to_string(), cx));
                        changed(&desktop, cx);
                    }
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

#[derive(Clone, Copy)]
pub(crate) struct PhotoPlacement {
    pub area: scoria::quick_config::Area,
    pub owner: scoria::quick_config::Area,
    pub scale: f64,
    pub zoom: f64,
    #[cfg(target_os = "linux")]
    parent: Option<u32>,
}
/// An owner can disappear before GPUI can run another callback. Hide its X11 photo immediately.
pub(crate) struct PhotoPrivacy(Box<dyn Fn()>);
impl Drop for PhotoPrivacy {
    fn drop(&mut self) {
        (self.0)();
    }
}
#[cfg(target_os = "linux")]
pub(crate) fn photo_privacy(window: &gpui::Window) -> Option<PhotoPrivacy> {
    linux::photo_privacy(window).ok()
}
#[cfg(not(target_os = "linux"))]
pub(crate) fn photo_privacy(_: &gpui::Window) -> Option<PhotoPrivacy> {
    None
}
pub(crate) fn activate_photo_owner(window: &mut gpui::Window) {
    #[cfg(target_os = "linux")]
    if linux::activate_photo_owner(window).is_ok() {
        return;
    }
    window.activate_window();
}
pub(crate) fn work_area(window: &gpui::Window) -> Option<gpui::Bounds<gpui::Pixels>> {
    #[cfg(target_os = "linux")]
    return linux::work_area(window).ok();
    #[cfg(not(target_os = "linux"))]
    {
        let _ = window;
        None
    }
}
pub(crate) fn initial_area(fallback: gpui::Bounds<gpui::Pixels>) -> gpui::Bounds<gpui::Pixels> {
    #[cfg(target_os = "linux")]
    return if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        linux::initial_area(fallback).unwrap_or(fallback)
    } else {
        fallback
    };
    #[cfg(not(target_os = "linux"))]
    fallback
}
pub(crate) fn size_window(
    window: &mut gpui::Window,
    minimum: scoria::app_size::Room,
    bounds: Option<scoria::app_size::Rect>,
) -> anyhow::Result<()> {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    return crate::size_native::apply(window, minimum, bounds);
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        #[cfg(target_os = "linux")]
        {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if HasWindowHandle::window_handle(window).is_ok_and(|handle| {
                matches!(
                    handle.as_raw(),
                    RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)
                )
            }) {
                return linux::size_window(window, minimum, bounds);
            }
            if HasWindowHandle::window_handle(window)
                .is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)))
            {
                window.set_resize_constraints(
                    Some(gpui::size(
                        gpui::px(minimum.width as f32),
                        gpui::px(minimum.height as f32),
                    )),
                    None,
                )?;
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = minimum;
        if let Some(bounds) = bounds {
            window.resize(gpui::size(
                gpui::px(bounds.width as f32),
                gpui::px(bounds.height as f32),
            ));
        }
        Ok(())
    }
}
pub(crate) fn photo_placement(window: &gpui::Window, cx: &gpui::App) -> PhotoPlacement {
    #[cfg(target_os = "linux")]
    if let Ok(mut placement) = linux::photo_placement(window) {
        placement.zoom = f64::from(crate::size_ui::resolved(window, cx));
        return placement;
    }
    let b = window.bounds();
    let area = crate::size_ui::area(window, cx);
    let convert = |b: gpui::Bounds<gpui::Pixels>| scoria::quick_config::Area {
        x: f64::from(f32::from(b.origin.x)),
        y: f64::from(f32::from(b.origin.y)),
        width: f64::from(f32::from(b.size.width)),
        height: f64::from(f32::from(b.size.height)),
    };
    PhotoPlacement {
        area: convert(area),
        owner: convert(b),
        scale: 1.,
        zoom: f64::from(crate::size_ui::resolved(window, cx)),
        #[cfg(target_os = "linux")]
        parent: None,
    }
}
pub(crate) fn photo_window(
    window: &mut gpui::Window,
    bounds: scoria::quick_config::Area,
    placement: PhotoPlacement,
    show: bool,
) -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    if placement.parent.is_some() {
        return linux::photo_window(window, bounds, placement.parent, show);
    }
    window.resize(gpui::size(
        gpui::px((bounds.width / placement.scale) as f32),
        gpui::px((bounds.height / placement.scale) as f32),
    ));
    if show {
        window.activate_window();
    }
    Ok(())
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
        let mut ticks = 0_u64;
        loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            if handle.read_with(cx, |_, _| ()).is_err() {
                break;
            }
            ticks = ticks.wrapping_add(1);
            if ticks.is_multiple_of(10) {
                let _ = handle.update(cx, |_, window, cx| crate::size_ui::refresh_area(window, cx));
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
