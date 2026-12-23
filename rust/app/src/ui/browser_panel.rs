use super::*;
use scoria::browser::{Browser, BrowserOptions, TabInfo};
use std::{collections::VecDeque, sync::Mutex};
struct BrowserSnapshot {
    tabs: Vec<TabInfo>,
    selected: Option<String>,
    png: Option<Vec<u8>>,
    copied: Option<String>,
}

#[derive(Clone)]
pub enum BrowserCommand {
    Go(String),
    New,
    Select(String),
    Close(String),
    Back,
    Forward,
    Reload,
    Refresh,
    Click(f64, f64),
    Text(String),
    Key(String, u32),
    Scroll(f64, f64, f64, f64),
    Copy(bool),
    ToggleTakeover,
    Dialog(bool),
}

pub(super) struct BrowserUi {
    pub manager: Arc<Mutex<Option<Arc<Browser>>>>,
    pub session: String,
    pub takeover: Arc<AtomicBool>,
    selected: Option<String>,
    tabs: Vec<TabInfo>,
    image: Option<Arc<gpui::Image>>,
    bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    focus: FocusHandle,
    queue: VecDeque<BrowserCommand>,
    pub(super) busy: bool,
    pub(super) error: String,
    epoch: u64,
}
impl BrowserUi {
    pub fn new(cx: &mut Context<Scoria>) -> Self {
        Self {
            manager: Arc::new(Mutex::new(None)),
            session: uuid::Uuid::new_v4().to_string(),
            takeover: Arc::new(AtomicBool::new(false)),
            selected: None,
            tabs: Vec::new(),
            image: None,
            bounds: Arc::new(Mutex::new(None)),
            focus: cx.focus_handle(),
            queue: VecDeque::new(),
            busy: false,
            error: String::new(),
            epoch: 0,
        }
    }
    pub fn reset(&mut self, session: String) {
        self.session = session;
        self.selected = None;
        self.tabs.clear();
        self.image = None;
        self.queue.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub(super) fn live_card_snapshot(&self) -> Option<(String, Option<Arc<gpui::Image>>)> {
        let tab = self
            .selected
            .as_deref()
            .and_then(|id| self.tabs.iter().find(|t| t.id == id))
            .or_else(|| self.tabs.first())?;
        if tab.url.is_empty() || tab.url == "about:blank" {
            return None;
        }
        let raw = tab.url.split("://").nth(1).unwrap_or(&tab.url);
        let host = raw
            .split('/')
            .next()
            .unwrap_or(&tab.url)
            .trim_start_matches("www.")
            .to_owned();
        Some((host, self.image.clone()))
    }
    fn point(&self, position: Point<Pixels>) -> Option<(f64, f64)> {
        let bounds = (*self.bounds.lock().ok()?)?;
        let w = f32::from(bounds.size.width);
        let h = f32::from(bounds.size.height);
        let scale = (w / 1280.).min(h / 720.);
        if scale <= 0. {
            return None;
        }
        let x = (f32::from(position.x - bounds.origin.x) - (w - 1280. * scale) / 2.) / scale;
        let y = (f32::from(position.y - bounds.origin.y) - (h - 720. * scale) / 2.) / scale;
        if !(0. ..1280.).contains(&x) || !(0. ..720.).contains(&y) {
            return None;
        }
        Some((f64::from(x), f64::from(y)))
    }
}

impl Scoria {
    pub(super) fn browser_command(&mut self, command: BrowserCommand, cx: &mut Context<Self>) {
        if matches!(command, BrowserCommand::ToggleTakeover) {
            let next = !self.browser.takeover.load(Ordering::Acquire);
            self.browser.takeover.store(next, Ordering::Release);
            cx.notify();
            return;
        }
        if matches!(command, BrowserCommand::Refresh)
            && (self.browser.busy || !self.browser.queue.is_empty())
        {
            return;
        }
        self.browser.queue.push_back(command);
        self.run_browser_queue(cx);
    }
    fn run_browser_queue(&mut self, cx: &mut Context<Self>) {
        if self.browser.busy {
            return;
        }
        let Some(command) = self.browser.queue.pop_front() else {
            return;
        };
        self.browser.busy = true;
        let manager = self.browser.manager.clone();
        let profile = self.profile.join("native-browser");
        let session = self.browser.session.clone();
        let epoch = self.browser.epoch;
        let selected = self.browser.selected.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    (|| -> anyhow::Result<BrowserSnapshot> {
                        let browser = {
                            let mut state = manager
                                .lock()
                                .map_err(|_| anyhow::anyhow!("Browser manager is unavailable"))?;
                            if state.is_none() {
                                *state = Some(Arc::new(Browser::launch(BrowserOptions {
                                    profile_dir: profile,
                                    software_rendering: std::env::var_os("LIBGL_ALWAYS_SOFTWARE")
                                        .is_some(),
                                    ..Default::default()
                                })?));
                            }
                            state.as_ref().unwrap().clone()
                        };
                        let tabs = browser.tabs(&session)?;
                        let mut selected = selected
                            .filter(|id| tabs.iter().any(|tab| &tab.id == id))
                            .or_else(|| tabs.first().map(|tab| tab.id.clone()));
                        let mut copied=None;
                        match command {
                            BrowserCommand::New => {
                                selected = Some(browser.create_tab(&session, "about:blank")?.id)
                            }
                            BrowserCommand::Go(url) => {
                                if let Some(id) = &selected {
                                    browser.navigate(id, &url)?;
                                } else {
                                    selected = Some(browser.create_tab(&session, &url)?.id);
                                }
                            }
                            BrowserCommand::Select(id) => {
                                if tabs.iter().any(|tab| tab.id == id) {
                                    selected = Some(id);
                                }
                            }
                            BrowserCommand::Close(id) => {
                                if tabs.iter().any(|tab| tab.id == id) {
                                    browser.close_tab(&id)?;
                                    if selected.as_ref() == Some(&id) {
                                        selected = None;
                                    }
                                }
                            }
                            other => {
                                if let Some(id) = &selected {
                                    match other {
                                        BrowserCommand::Back => {
                                            browser.back(id)?;
                                        }
                                        BrowserCommand::Forward => {
                                            browser.forward(id)?;
                                        }
                                        BrowserCommand::Reload => {
                                            browser.reload(id)?;
                                        }
                                        BrowserCommand::Click(x, y) => browser.click(id, x, y)?,
                                        BrowserCommand::Text(text) => {
                                            browser.insert_text(id, &text)?
                                        }
                                        BrowserCommand::Key(key, modifiers) => {
                                            browser.key(id, &key, modifiers)?
                                        }
                                        BrowserCommand::Scroll(x, y, dx, dy) => {
                                            browser.scroll(id, x, y, dx, dy)?
                                        }
                                    BrowserCommand::Copy(cut)=>{
                                        let result=browser.evaluate(id,&format!(r#"(()=>{{const e=document.activeElement;let text='';if(e && /^(INPUT|TEXTAREA)$/.test(e.tagName)){{if(e.type==='password')return '';const start=e.selectionStart,end=e.selectionEnd;if(start==null||end==null)return '';text=e.value.slice(start,end);if({cut}){{e.setRangeText('',start,end,'end');e.dispatchEvent(new Event('input',{{bubbles:true}}));}}}}else{{text=window.getSelection()?.toString()||'';if({cut} && e?.isContentEditable)document.execCommand('delete');}}return text;}})()"#))?;
                                        copied=result.as_str().map(str::to_owned);
                                    }
                                    BrowserCommand::Dialog(accept) => {
                                        let _ = browser.handle_dialog(id, accept, "");
                                    }
                                        _ => {}
                                    }
                                }
                            }
                        }
                        let tabs = browser.tabs(&session)?;
                        let selected = selected.or_else(|| tabs.first().map(|tab| tab.id.clone()));
                        let screenshot = selected
                            .as_ref()
                            .map(|id| browser.screenshot(id))
                            .transpose()?;
                        Ok(BrowserSnapshot{tabs,selected,png:screenshot,copied})
                    })()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.browser.busy = false;
                if this.browser.epoch == epoch {
                    match result {
                        Ok(BrowserSnapshot{tabs, selected, png,copied}) => {
                            if let Some(text)=copied {cx.write_to_clipboard(ClipboardItem::new_string(text));}
                            let previous = this
                                .browser
                                .tabs
                                .iter()
                                .find(|tab| Some(&tab.id) == this.browser.selected.as_ref())
                                .map(|tab| tab.url.clone());
                            let address = tabs
                                .iter()
                                .find(|tab| Some(&tab.id) == selected.as_ref())
                                .map(|tab| tab.url.clone());
                            if address != previous {
                                this.inputs["browser-url"].update(cx, |input, cx| {
                                    input.set_external_text(address.unwrap_or_default(), cx)
                                });
                            }
                            this.browser.tabs = tabs;
                            this.browser.selected = selected;
                            this.browser.image = png.map(|png| {
                                Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Png, png))
                            });
                            this.browser.error.clear();
                        }
                        Err(error) => this.browser.error = format!("{error:#}"),
                    }
                }
                this.run_browser_queue(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn browser_view(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette();
        let bounds = self.browser.bounds.clone();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(design(6.))
            .p(design(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(design(6.))
                    .child(self.button(
                        "browser-back-chat",
                        "Back to chat",
                        Command::View("chats".into()),
                        cx,
                    ))
                    .child(self.button(
                        "browser-new",
                        "+ Tab",
                        Command::Browser(BrowserCommand::New),
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .children(self.browser.tabs.iter().map(|tab| {
                        div()
                            .flex()
                            .rounded(design(8.))
                            .bg(rgb(if Some(&tab.id) == self.browser.selected.as_ref() {
                                p.raised
                            } else {
                                p.surface
                            }))
                            .child(self.button(
                                format!("browser-tab-{}", tab.id),
                                tab.title.chars().take(28).collect::<String>(),
                                Command::Browser(BrowserCommand::Select(tab.id.clone())),
                                cx,
                            ))
                            .child(self.icon_button(
                                format!("browser-close-{}", tab.id),
                                "",
                                "settings-close.svg",
                                13.,
                                Command::Browser(BrowserCommand::Close(tab.id.clone())),
                                cx,
                            ))
                            .into_any_element()
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(design(4.))
                    .child(
                        div()
                            .id("browser-back")
                            .role(Role::Button)
                            .aria_label("Back")
                            .size(design(28.))
                            .rounded(design(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.raised)))
                            .child(
                                svg()
                                    .path("ask-back.svg")
                                    .size(design(14.))
                                    .text_color(rgb(p.text)),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command(Command::Browser(BrowserCommand::Back), window, cx)
                            })),
                    )
                    .child(
                        div()
                            .id("browser-forward")
                            .role(Role::Button)
                            .aria_label("Forward")
                            .size(design(28.))
                            .rounded(design(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.raised)))
                            .child(
                                svg()
                                    .path("ask-next.svg")
                                    .size(design(14.))
                                    .text_color(rgb(p.text)),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command(Command::Browser(BrowserCommand::Forward), window, cx)
                            })),
                    )
                    .child(
                        div()
                            .id("browser-reload")
                            .role(Role::Button)
                            .aria_label("Reload")
                            .size(design(28.))
                            .rounded(design(8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(move |s| s.bg(rgb(p.raised)))
                            .child(
                                svg()
                                    .path("refresh.svg")
                                    .size(design(14.))
                                    .text_color(rgb(p.text)),
                            )
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.command(Command::Browser(BrowserCommand::Reload), window, cx)
                            })),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.field("browser-url", 40.)),
                    )
                    .child(self.button(
                        "browser-go",
                        "Go",
                        Command::Browser(BrowserCommand::Go(self.input_text("browser-url", cx))),
                        cx,
                    ))
                    .child(self.button(
                        "browser-takeover",
                        if self.browser.takeover.load(Ordering::Acquire) {
                            "Release"
                        } else {
                            "Takeover"
                        },
                        Command::Browser(BrowserCommand::ToggleTakeover),
                        cx,
                    ))
                    .child(self.button(
                        "browser-dialog-dismiss",
                        "Dismiss alert",
                        Command::Browser(BrowserCommand::Dialog(false)),
                        cx,
                    )),
            )
            .when(!self.browser.error.is_empty(), |s| {
                s.child(self.hint(self.browser.error.clone()))
            })
            .child(
                div()
                    .id("browser-viewport")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .bg(rgb(0xffffff))
                    .track_focus(&self.browser.focus)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            if let Some((x, y)) = this.browser.point(event.position) {
                                window.focus(&this.browser.focus, cx);
                                this.browser_command(BrowserCommand::Click(x, y), cx);
                                cx.stop_propagation();
                            }
                        }),
                    )
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        let key = &event.keystroke;
                        let mods = key.modifiers;
                        if (mods.control || mods.platform) && key.key == "q" {
                            return;
                        }
                        if (mods.control || mods.platform)
                            && matches!(key.key.as_str(), "c" | "x" | "v")
                        {
                            if key.key == "v" {
                                if let Some(text) =
                                    cx.read_from_clipboard().and_then(|item| item.text())
                                {
                                    this.browser_command(BrowserCommand::Text(text), cx);
                                }
                            } else {
                                this.browser_command(BrowserCommand::Copy(key.key == "x"), cx);
                            }
                            cx.stop_propagation();
                            return;
                        }
                        let command = if !mods.control
                            && !mods.platform
                            && !mods.alt
                            && key.key_char.as_ref().is_some_and(|text| {
                                !text.is_empty() && text.chars().all(|c| !c.is_control())
                            }) {
                            BrowserCommand::Text(key.key_char.clone().unwrap())
                        } else {
                            let name = match key.key.as_str() {
                                "enter" => "Enter",
                                "backspace" => "Backspace",
                                "delete" => "Delete",
                                "escape" => "Escape",
                                "tab" => "Tab",
                                "left" => "ArrowLeft",
                                "right" => "ArrowRight",
                                "up" => "ArrowUp",
                                "down" => "ArrowDown",
                                "home" => "Home",
                                "end" => "End",
                                "pageup" => "PageUp",
                                "pagedown" => "PageDown",
                                other => other,
                            };
                            BrowserCommand::Key(
                                name.into(),
                                u32::from(mods.alt)
                                    | (u32::from(mods.control) * 2)
                                    | (u32::from(mods.platform) * 4)
                                    | (u32::from(mods.shift) * 8),
                            )
                        };
                        this.browser_command(command, cx);
                        cx.stop_propagation();
                    }))
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        if let Some((x, y)) = this.browser.point(event.position) {
                            let (dx, dy) = match event.delta {
                                ScrollDelta::Pixels(delta) => {
                                    (f64::from(f32::from(delta.x)), f64::from(f32::from(delta.y)))
                                }
                                ScrollDelta::Lines(delta) => {
                                    (f64::from(delta.x) * 40., f64::from(delta.y) * 40.)
                                }
                            };
                            this.browser_command(BrowserCommand::Scroll(x, y, -dx, -dy), cx);
                            cx.stop_propagation();
                        }
                    }))
                    .when_some(self.browser.image.clone(), |s, image| {
                        s.child(img(image).size_full().object_fit(ObjectFit::Contain))
                    })
                    .child(
                        canvas(
                            move |area, _, _| {
                                if let Ok(mut bounds) = bounds.lock() {
                                    *bounds = Some(area);
                                }
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    ),
            )
            .into_any_element()
    }
}
