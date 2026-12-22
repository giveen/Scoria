//! Native full-agent `browser_*` tool schemas, snapshot ref state, and CDP execution.
use crate::{
    agent_extra_tools::ToolReply,
    browser::{Browser, TabInfo},
    tools,
};
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use image::{GenericImageView, ImageFormat};
use scraper::{Html, Selector};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const PAGE_CHARS: usize = 40_000;
const UPLOAD_MAX_ONE: u64 = 100 * 1024 * 1024;
const UPLOAD_MAX_TOTAL: u64 = 200 * 1024 * 1024;

pub fn schemas() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "browser_navigate",
                "description": "Open a page in the built-in browser, the panel on the right of the app where the user's own logins live. Returns a snapshot of the screen: text, and the elements you can use, each with a [number].",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "url": { "type": "string", "description": "An address (https://example.com or example.com), a local file path, words to search on Google, or back, forward, reload" }
                    },
                    "required": ["url"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_snapshot",
                "description": "Describe what the page in the built-in browser shows right now: text, and the elements you can use with their [numbers]. Only what is on screen, unless full is true.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "full": { "type": "boolean", "description": "Cover the whole page, not only the visible part" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_click",
                "description": "Click in the built-in browser like a person with a mouse: pass ref, the [number] from the latest snapshot, or x and y in page pixels read from a screenshot. Returns the new snapshot.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "ref": { "type": "integer", "description": "Element [number] from the latest snapshot" },
                        "x": { "type": "number", "description": "Horizontal position in page pixels, instead of ref" },
                        "y": { "type": "number", "description": "Vertical position in page pixels, instead of ref" },
                        "double": { "type": "boolean", "description": "Double click" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_type",
                "description": "Type into a field in the built-in browser: clicks field ref, replaces its text and types like a keyboard. submit true presses Enter after. Without ref it types where the focus is.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "ref": { "type": "integer", "description": "Field [number] from the latest snapshot" },
                        "text": { "type": "string", "description": "What to type" },
                        "submit": { "type": "boolean", "description": "Press Enter after typing" },
                        "clear": { "type": "boolean", "description": "false keeps the text already in the field and adds to it" }
                    },
                    "required": ["text"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_select",
                "description": "Choose an option of a dropdown list (a select element) in the built-in browser by its visible text or value. Menus built from other elements are opened with a click and chosen with a click.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "ref": { "type": "integer", "description": "The list [number] from the latest snapshot" },
                        "option": { "type": "string", "description": "Option text or value" }
                    },
                    "required": ["ref", "option"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_press",
                "description": "Press a key or a combination in the built-in browser: Enter, Escape, Tab, Backspace, Delete, Space, ArrowDown, PageDown, Home, End, Control+A, Shift+Tab and so on.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "key": { "type": "string", "description": "Key name or combination" },
                        "times": { "type": "integer", "description": "How many times, 1 by default" }
                    },
                    "required": ["key"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_scroll",
                "description": "Scroll the page in the built-in browser down or up by a share of the screen, or bring element ref into view. Returns the new snapshot.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "direction": { "type": "string", "enum": ["down", "up"], "description": "down by default" },
                        "amount": { "type": "number", "description": "How many screens, 0.8 by default" },
                        "ref": { "type": "integer", "description": "Scroll this element into view instead" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_screenshot",
                "description": "Capture the page in the built-in browser, not the desktop or app frame. Returns an inline preview. To attach the screenshot on a website, pass save_to: it creates a new normal unencrypted PNG file at original resolution and reports its path.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "full_page": { "type": "boolean" },
                        "save_to": { "type": "string", "minLength": 1 },
                        "ref": { "type": "integer" },
                        "x": { "type": "number" },
                        "y": { "type": "number" },
                        "width": { "type": "number" },
                        "height": { "type": "number" },
                        "description": { "type": "string" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_upload",
                "description": "Select local files in this browser page for an attachment or upload. Pass a file input ref from the latest snapshot, including a hidden input; or omit ref after browser_click opened an attachment file chooser.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "paths": { "type": "array", "minItems": 1, "maxItems": 10, "items": { "type": "string" } },
                        "ref": { "type": "integer" },
                        "replace": { "type": "boolean" },
                        "description": { "type": "string" }
                    },
                    "required": ["paths"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_read",
                "description": "Read the whole text of the page open in the built-in browser, with headings, lists and links, as the user sees it: signed in and after scripts ran. Long pages come in parts, pass start to read further.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "start": { "type": "integer", "description": "Character to start from when reading further" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_wait",
                "description": "Wait in the built-in browser until some text appears on the page, or for a number of seconds, then return the snapshot.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "text": { "type": "string", "description": "Text to wait for" },
                        "seconds": { "type": "number", "description": "How long to wait at most, 15 by default with text" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_tabs",
                "description": "Tabs of the built-in browser: list them, open a new one (with url to load a page in it), switch to tab n or close it. The other browser tools act on the active tab.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "new", "switch", "close"] },
                        "url": { "type": "string", "description": "For new: what to open in it" },
                        "tab": { "type": "integer", "description": "For switch and close: the tab number from the list" }
                    },
                    "required": ["action"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "browser_dialog",
                "description": "Accept or dismiss an open JavaScript alert, confirm, or prompt dialog on the active tab.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "accept": { "type": "boolean", "description": "true to accept/OK, false to dismiss/Cancel" },
                        "prompt_text": { "type": "string", "description": "Optional text to enter for a prompt() dialog" }
                    },
                    "required": ["accept"]
                }
            }
        }),
    ]
}

#[derive(Clone, Debug)]
struct RefEntry {
    browser_ref: String,
    summary: String,
    box_rect: (f64, f64, f64, f64),
    #[allow(dead_code)]
    role: String,
}

#[derive(Default)]
struct SessionState {
    active_tab: Option<String>,
    refs: BTreeMap<usize, RefEntry>,
    page_url: String,
}

#[derive(Clone)]
pub struct BrowserAgentSession {
    browser: Arc<Browser>,
    chat: String,
    state: Arc<Mutex<SessionState>>,
    takeover: Arc<AtomicBool>,
}

impl BrowserAgentSession {
    pub fn new(browser: Arc<Browser>, chat: impl Into<String>) -> Self {
        Self::with_takeover(browser, chat, Arc::new(AtomicBool::new(false)))
    }

    pub fn with_takeover(
        browser: Arc<Browser>,
        chat: impl Into<String>,
        takeover: Arc<AtomicBool>,
    ) -> Self {
        Self {
            browser,
            chat: chat.into(),
            state: Arc::new(Mutex::new(SessionState::default())),
            takeover,
        }
    }

    pub fn is_takeover(&self) -> bool {
        self.takeover.load(Ordering::Acquire)
    }

    pub fn ref_summary(&self, num: usize) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|s| s.refs.get(&num).map(|r| r.summary.clone()))
    }

    pub fn current_page(&self) -> Option<String> {
        self.state
            .lock()
            .ok()
            .map(|s| s.page_url.clone())
            .filter(|u| !u.is_empty())
    }

    fn ensure_tab(&self) -> Result<String> {
        let mut st = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Browser session lock poisoned"))?;
        if let Some(id) = &st.active_tab
            && self.browser.info(id).is_ok()
        {
            return Ok(id.clone());
        }
        let existing = self.browser.tabs(&self.chat)?;
        if let Some(first) = existing.first() {
            st.active_tab = Some(first.id.clone());
            return Ok(first.id.clone());
        }
        let created = self.browser.create_tab(&self.chat, "about:blank")?;
        st.active_tab = Some(created.id.clone());
        Ok(created.id)
    }

    fn tabs_line(&self, active_id: &str) -> String {
        let Ok(tabs) = self.browser.tabs(&self.chat) else {
            return String::new();
        };
        if tabs.len() <= 1 {
            return String::new();
        }
        let list = tabs
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let mark = if t.id == active_id { "*" } else { "" };
                format!(
                    "[{}{mark}] {}",
                    i + 1,
                    if t.title.is_empty() { &t.url } else { &t.title }
                )
            })
            .collect::<Vec<_>>()
            .join("  ");
        format!("Tabs: {list}")
    }

    fn snapshot_tab(&self, tab_id: &str, full: bool) -> Result<String> {
        let data = self.browser.read(tab_id)?;
        let url = data["url"].as_str().unwrap_or("").to_owned();
        let title = data["title"].as_str().unwrap_or("").to_owned();
        let text = data["text"].as_str().unwrap_or("").to_owned();
        let mut new_refs = BTreeMap::new();
        let mut el_lines = Vec::new();
        if let Some(elements) = data["elements"].as_array() {
            for (idx, el) in elements.iter().enumerate() {
                let num = idx + 1;
                let browser_ref = el["ref"].as_str().unwrap_or("").to_owned();
                let role = el["role"].as_str().unwrap_or("element").to_owned();
                let label = el["label"].as_str().unwrap_or("").trim();
                let val = el["value"].as_str().unwrap_or("").trim();
                let bx = el.pointer("/box/x").and_then(Value::as_f64).unwrap_or(0.0);
                let by = el.pointer("/box/y").and_then(Value::as_f64).unwrap_or(0.0);
                let bw = el
                    .pointer("/box/width")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let bh = el
                    .pointer("/box/height")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let summary = if label.is_empty() {
                    role.clone()
                } else {
                    format!("{role} \"{label}\"")
                };
                if !browser_ref.is_empty() {
                    new_refs.insert(
                        num,
                        RefEntry {
                            browser_ref,
                            summary: summary.clone(),
                            box_rect: (bx, by, bw, bh),
                            role: role.clone(),
                        },
                    );
                }
                let val_part = if val.is_empty() {
                    String::new()
                } else {
                    format!(" = \"{val}\"")
                };
                el_lines.push(format!("[{num}] {summary}{val_part}"));
            }
        }
        {
            let mut st = self
                .state
                .lock()
                .map_err(|_| anyhow::anyhow!("Browser session lock poisoned"))?;
            st.refs = new_refs;
            st.page_url = url.clone();
        }
        let body_text = if full {
            text
        } else {
            text.chars().take(8000).collect()
        };
        let tabs = self.tabs_line(tab_id);
        let mut out = Vec::new();
        if !tabs.is_empty() {
            out.push(tabs);
        }
        out.push(format!("Page: {title} ({url})"));
        if !el_lines.is_empty() {
            out.push(format!("Elements:\n{}", el_lines.join("\n")));
        }
        if !body_text.trim().is_empty() {
            out.push(format!("Text:\n{}", body_text.trim()));
        }
        Ok(out.join("\n\n"))
    }

    fn get_ref(&self, num: usize) -> Result<RefEntry> {
        let st = self
            .state
            .lock()
            .map_err(|_| anyhow::anyhow!("Browser session lock poisoned"))?;
        st.refs
            .get(&num)
            .cloned()
            .with_context(|| format!("Unknown element [{num}]; call browser_snapshot first"))
    }

    pub fn capture_picture_item(&self, item: &Value, cancel: &AtomicBool) -> Result<String> {
        ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
        let tab_id = self.ensure_tab()?;
        let png = self.browser.screenshot(&tab_id)?;
        let img = image::load_from_memory(&png)?;
        let cropped = if let Some(ref_num) = item.get("ref").and_then(Value::as_u64) {
            let entry = self.get_ref(ref_num as usize)?;
            let (x, y, w, h) = entry.box_rect;
            crop_clamped(&img, x, y, w, h)
        } else if let (Some(x), Some(y), Some(w), Some(h)) = (
            item.get("x").and_then(Value::as_f64),
            item.get("y").and_then(Value::as_f64),
            item.get("width").and_then(Value::as_f64),
            item.get("height").and_then(Value::as_f64),
        ) {
            crop_clamped(&img, x, y, w, h)
        } else {
            img
        };
        let mut buf = Cursor::new(Vec::new());
        cropped.write_to(&mut buf, ImageFormat::WebP)?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(buf.into_inner());
        Ok(format!("data:image/webp;base64,{b64}"))
    }

    pub fn execute(
        &self,
        name: &str,
        args: &Value,
        cwd: &Path,
        private_root: &Path,
        cancel: &AtomicBool,
    ) -> Result<ToolReply> {
        ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
        let mutating = matches!(
            name,
            "browser_navigate"
                | "browser_click"
                | "browser_type"
                | "browser_select"
                | "browser_press"
                | "browser_scroll"
                | "browser_upload"
        ) || (name == "browser_tabs"
            && args.get("action").and_then(Value::as_str) != Some("list"));
        if mutating && self.is_takeover() {
            bail!("Browser is under user takeover; release takeover before continuing.");
        }
        match name {
            "browser_dialog" => {
                let tab_id = self.ensure_tab()?;
                let accept = args.get("accept").and_then(Value::as_bool).unwrap_or(true);
                let prompt = args
                    .get("prompt_text")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                self.browser.handle_dialog(&tab_id, accept, prompt)?;
                Ok(ToolReply::text_only(if accept {
                    "Accepted browser dialog"
                } else {
                    "Dismissed browser dialog"
                }))
            }
            "browser_tabs" => {
                let action = args.get("action").and_then(Value::as_str).unwrap_or("");
                match action {
                    "list" => {
                        let active = self.ensure_tab()?;
                        let tabs = self.browser.tabs(&self.chat)?;
                        let lines: Vec<String> = tabs
                            .iter()
                            .enumerate()
                            .map(|(i, t)| {
                                format!(
                                    "[{}]{} {} ({})",
                                    i + 1,
                                    if t.id == active { " (active)" } else { "" },
                                    if t.title.is_empty() {
                                        "Untitled"
                                    } else {
                                        &t.title
                                    },
                                    t.url
                                )
                            })
                            .collect();
                        Ok(ToolReply::text_only(lines.join("\n")))
                    }
                    "new" => {
                        let url = args
                            .get("url")
                            .and_then(Value::as_str)
                            .map(resolve_nav_target)
                            .unwrap_or_else(|| "about:blank".into());
                        let tab = self.browser.create_tab(&self.chat, &url)?;
                        self.state.lock().unwrap().active_tab = Some(tab.id.clone());
                        let snap = self.snapshot_tab(&tab.id, false)?;
                        Ok(ToolReply::text_only(snap))
                    }
                    "switch" => {
                        let idx = args
                            .get("tab")
                            .and_then(Value::as_u64)
                            .context("tab number is required")?
                            as usize;
                        let tabs = self.browser.tabs(&self.chat)?;
                        let target = tabs
                            .get(idx.saturating_sub(1))
                            .filter(|_| idx >= 1)
                            .context("Unknown tab number")?;
                        self.state.lock().unwrap().active_tab = Some(target.id.clone());
                        let snap = self.snapshot_tab(&target.id, false)?;
                        Ok(ToolReply::text_only(snap))
                    }
                    "close" => {
                        let tabs = self.browser.tabs(&self.chat)?;
                        let idx = args.get("tab").and_then(Value::as_u64).unwrap_or(1) as usize;
                        let target = tabs
                            .get(idx.saturating_sub(1))
                            .filter(|_| idx >= 1)
                            .context("Unknown tab number")?;
                        self.browser.close_tab(&target.id)?;
                        let remaining = self.browser.tabs(&self.chat)?;
                        self.state.lock().unwrap().active_tab =
                            remaining.first().map(|t| t.id.clone());
                        Ok(ToolReply::text_only(format!("Closed tab {idx}")))
                    }
                    _ => bail!("action must be list, new, switch, or close"),
                }
            }
            "browser_navigate" => {
                let raw = args
                    .get("url")
                    .and_then(Value::as_str)
                    .context("url must be a string")?
                    .trim();
                let tab_id = self.ensure_tab()?;
                let _info: TabInfo = match raw.to_ascii_lowercase().as_str() {
                    "back" => self.browser.back(&tab_id)?,
                    "forward" => self.browser.forward(&tab_id)?,
                    "reload" => self.browser.reload(&tab_id)?,
                    _ => self.browser.navigate(&tab_id, &resolve_nav_target(raw))?,
                };
                let snap = self.snapshot_tab(&tab_id, false)?;
                Ok(ToolReply::text_only(snap))
            }
            "browser_snapshot" => {
                let full = args.get("full").and_then(Value::as_bool).unwrap_or(false);
                let tab_id = self.ensure_tab()?;
                Ok(ToolReply::text_only(self.snapshot_tab(&tab_id, full)?))
            }
            "browser_click" => {
                let tab_id = self.ensure_tab()?;
                let double = args.get("double").and_then(Value::as_bool).unwrap_or(false);
                if let Some(ref_num) = args.get("ref").and_then(Value::as_u64) {
                    let entry = self.get_ref(ref_num as usize)?;
                    self.browser.click_ref(&tab_id, &entry.browser_ref)?;
                    if double {
                        self.browser.click_ref(&tab_id, &entry.browser_ref)?;
                    }
                } else if let (Some(x), Some(y)) = (
                    args.get("x").and_then(Value::as_f64),
                    args.get("y").and_then(Value::as_f64),
                ) {
                    self.browser.click(&tab_id, x, y)?;
                    if double {
                        self.browser.click(&tab_id, x, y)?;
                    }
                } else {
                    bail!("Pass ref or x and y coordinates to browser_click");
                }
                Ok(ToolReply::text_only(self.snapshot_tab(&tab_id, false)?))
            }
            "browser_type" => {
                let tab_id = self.ensure_tab()?;
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .context("text must be a string")?;
                let clear = args.get("clear").and_then(Value::as_bool).unwrap_or(true);
                let submit = args.get("submit").and_then(Value::as_bool).unwrap_or(false);
                if let Some(ref_num) = args.get("ref").and_then(Value::as_u64) {
                    let entry = self.get_ref(ref_num as usize)?;
                    if clear {
                        self.browser.fill_ref(&tab_id, &entry.browser_ref, text)?;
                    } else {
                        self.browser.click_ref(&tab_id, &entry.browser_ref)?;
                        self.browser.insert_text(&tab_id, text)?;
                    }
                } else {
                    self.browser.insert_text(&tab_id, text)?;
                }
                if submit {
                    self.browser.key(&tab_id, "Enter", 0)?;
                }
                Ok(ToolReply::text_only(self.snapshot_tab(&tab_id, false)?))
            }
            "browser_select" => {
                let tab_id = self.ensure_tab()?;
                let ref_num = args
                    .get("ref")
                    .and_then(Value::as_u64)
                    .context("ref must be an integer")? as usize;
                let option = args
                    .get("option")
                    .and_then(Value::as_str)
                    .context("option must be a string")?;
                let entry = self.get_ref(ref_num)?;
                self.browser
                    .select_ref(&tab_id, &entry.browser_ref, option)?;
                Ok(ToolReply::text_only(self.snapshot_tab(&tab_id, false)?))
            }
            "browser_press" => {
                let tab_id = self.ensure_tab()?;
                let raw_key = args
                    .get("key")
                    .and_then(Value::as_str)
                    .context("key must be a string")?;
                let times = args
                    .get("times")
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, 50);
                let (key, modifiers) = parse_key_combo(raw_key);
                for _ in 0..times {
                    ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
                    self.browser.key(&tab_id, &key, modifiers)?;
                }
                Ok(ToolReply::text_only(self.snapshot_tab(&tab_id, false)?))
            }
            "browser_scroll" => {
                let tab_id = self.ensure_tab()?;
                if let Some(ref_num) = args.get("ref").and_then(Value::as_u64) {
                    let entry = self.get_ref(ref_num as usize)?;
                    let (_, by, _, _) = entry.box_rect;
                    self.browser
                        .evaluate(&tab_id, &format!("window.scrollBy(0, {by})"))?;
                } else {
                    let dir = args
                        .get("direction")
                        .and_then(Value::as_str)
                        .unwrap_or("down");
                    let amount = args
                        .get("amount")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.8)
                        .clamp(0.05, 10.0);
                    let info = self.browser.info(&tab_id)?;
                    let sign = if dir == "up" { -1.0 } else { 1.0 };
                    let dy = sign * amount * f64::from(info.height);
                    self.browser.scroll(
                        &tab_id,
                        f64::from(info.width) / 2.0,
                        f64::from(info.height) / 2.0,
                        0.0,
                        dy,
                    )?;
                }
                Ok(ToolReply::text_only(self.snapshot_tab(&tab_id, false)?))
            }
            "browser_screenshot" => {
                let tab_id = self.ensure_tab()?;
                let png = self.browser.screenshot(&tab_id)?;
                let img = image::load_from_memory(&png)?;
                let out_img = if let Some(ref_num) = args.get("ref").and_then(Value::as_u64) {
                    let entry = self.get_ref(ref_num as usize)?;
                    let (x, y, w, h) = entry.box_rect;
                    crop_clamped(&img, x, y, w, h)
                } else if let (Some(x), Some(y), Some(w), Some(h)) = (
                    args.get("x").and_then(Value::as_f64),
                    args.get("y").and_then(Value::as_f64),
                    args.get("width").and_then(Value::as_f64),
                    args.get("height").and_then(Value::as_f64),
                ) {
                    crop_clamped(&img, x, y, w, h)
                } else {
                    img
                };
                let (w, h) = out_img.dimensions();
                let mut png_bytes = Cursor::new(Vec::new());
                out_img.write_to(&mut png_bytes, ImageFormat::Png)?;
                let png_bytes = png_bytes.into_inner();
                let mut text = format!("Screenshot of the built-in browser ({w}×{h}).");
                if let Some(save_to) = args.get("save_to").and_then(Value::as_str) {
                    let dest = validate_screenshot_save_path(cwd, private_root, save_to)?;
                    if let Some(parent) = dest.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&dest, &png_bytes)?;
                    text = format!("Screenshot saved to {} ({w}×{h}).", dest.display());
                }
                let b64 = base64::engine::general_purpose::STANDARD.encode(&png_bytes);
                let url = format!("data:image/png;base64,{b64}");
                Ok(ToolReply {
                    text,
                    images: vec![
                        json!({"label": "Screenshot of the built-in browser", "url": url}),
                    ],
                    raw: json!({"width": w, "height": h}),
                })
            }
            "browser_upload" => {
                let tab_id = self.ensure_tab()?;
                let raw_paths = args
                    .get("paths")
                    .and_then(Value::as_array)
                    .context("paths must be an array")?;
                let path_strs: Vec<&str> = raw_paths
                    .iter()
                    .map(|v| v.as_str().context("Each upload path must be a string"))
                    .collect::<Result<Vec<_>>>()?;
                let validated = validate_upload_paths(cwd, private_root, &path_strs)?;
                if let Some(ref_num) = args.get("ref").and_then(Value::as_u64) {
                    let _ = self.get_ref(ref_num as usize)?;
                }
                let selector = "input[type=\"file\"]".to_owned();
                self.browser
                    .upload_files(&tab_id, &selector, &validated, cwd, private_root)?;
                Ok(ToolReply::text_only(format!(
                    "Selected {} file(s) for upload.",
                    validated.len()
                )))
            }
            "browser_read" => {
                let tab_id = self.ensure_tab()?;
                let start = args.get("start").and_then(Value::as_u64).unwrap_or(0) as usize;
                let res = self.browser.evaluate(
                    &tab_id,
                    "({url: location.href, html: document.documentElement?.outerHTML || ''})",
                )?;
                let url = res["url"].as_str().unwrap_or("");
                let html = res["html"].as_str().unwrap_or("");
                Ok(ToolReply::text_only(paginate_readable_html(
                    url, html, start,
                )))
            }
            "browser_wait" => {
                let tab_id = self.ensure_tab()?;
                let text = args
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_owned();
                let secs = args
                    .get("seconds")
                    .and_then(Value::as_f64)
                    .unwrap_or(if text.is_empty() { 1.0 } else { 15.0 })
                    .clamp(0.1, 30.0);
                let deadline = Instant::now() + Duration::from_secs_f64(secs);
                loop {
                    ensure!(!cancel.load(Ordering::Acquire), "Request cancelled");
                    if !text.is_empty() {
                        let page_text = self
                            .browser
                            .evaluate(&tab_id, "document.body?.innerText || ''")?
                            .as_str()
                            .unwrap_or("")
                            .to_owned();
                        if page_text.contains(&text) {
                            break;
                        }
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    std::thread::sleep((deadline - now).min(Duration::from_millis(100)));
                }
                Ok(ToolReply::text_only(self.snapshot_tab(&tab_id, false)?))
            }
            _ => bail!("Unknown browser tool {name}"),
        }
    }
}

/// Resolve URL or search terms matching `browser_navigate`.
pub fn resolve_nav_target(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "about:blank" {
        return "about:blank".into();
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_owned();
    }
    if !trimmed.contains(' ') && trimmed.contains('.') {
        return format!("https://{trimmed}");
    }
    let encoded =
        percent_encoding::utf8_percent_encode(trimmed, percent_encoding::NON_ALPHANUMERIC)
            .to_string();
    format!("https://www.google.com/search?q={encoded}")
}

/// Parse `"Control+A"`, `"Shift+Tab"`, `"Enter"`, etc. into `(key, cdp_modifier_bitmask)`.
/// CDP bitmask: Alt=1, Control=2, Meta=4, Shift=8.
pub fn parse_key_combo(raw: &str) -> (String, u32) {
    let mut mods = 0u32;
    let parts: Vec<&str> = raw
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        return (String::new(), 0);
    }
    for part in &parts[..parts.len() - 1] {
        match part.to_ascii_lowercase().as_str() {
            "alt" | "option" => mods |= 1,
            "control" | "ctrl" => mods |= 2,
            "meta" | "command" | "cmd" | "super" => mods |= 4,
            "shift" => mods |= 8,
            _ => {}
        }
    }
    let key = parts.last().copied().unwrap_or("");
    let normalized = match key.to_ascii_lowercase().as_str() {
        "esc" | "escape" => "Escape".into(),
        "enter" | "return" => "Enter".into(),
        "space" | " " => " ".into(),
        "tab" => "Tab".into(),
        "backspace" => "Backspace".into(),
        "delete" | "del" => "Delete".into(),
        "arrowup" | "up" => "ArrowUp".into(),
        "arrowdown" | "down" => "ArrowDown".into(),
        "arrowleft" | "left" => "ArrowLeft".into(),
        "arrowright" | "right" => "ArrowRight".into(),
        "pageup" => "PageUp".into(),
        "pagedown" => "PageDown".into(),
        "home" => "Home".into(),
        "end" => "End".into(),
        _ => key.to_owned(),
    };
    (normalized, mods)
}

/// Validate `browser_screenshot` `save_to`: strictly safe path, never overwrites existing file.
pub fn validate_screenshot_save_path(
    cwd: &Path,
    private_root: &Path,
    save_to: &str,
) -> Result<PathBuf> {
    let trimmed = save_to.trim();
    ensure!(!trimmed.is_empty(), "save_to must not be empty");
    let dest = tools::resolve_file(cwd, private_root, trimmed)?;
    ensure!(
        !dest.exists(),
        "Screenshot destination already exists and will not be overwritten: {}",
        dest.display()
    );
    Ok(dest)
}

/// Validate `browser_upload` paths: 1..=10 regular files, ≤100 MiB each, ≤200 MiB total,
/// refusing private profile and other projectless chat directories.
pub fn validate_upload_paths(
    cwd: &Path,
    private_root: &Path,
    paths: &[&str],
) -> Result<Vec<PathBuf>> {
    ensure!(
        !paths.is_empty() && paths.len() <= 10,
        "Provide 1 to 10 local file paths for browser_upload"
    );
    let mut out = Vec::with_capacity(paths.len());
    let mut total = 0u64;
    for raw in paths {
        let full = tools::resolve_file(cwd, private_root, raw)?;
        let meta = fs::metadata(&full)
            .with_context(|| format!("Upload file does not exist: {}", full.display()))?;
        ensure!(
            meta.is_file(),
            "Upload path must be a regular file, not a folder: {}",
            full.display()
        );
        let size = meta.len();
        ensure!(
            size <= UPLOAD_MAX_ONE,
            "Upload file exceeds 100 MiB limit: {}",
            full.display()
        );
        total = total.saturating_add(size);
        ensure!(
            total <= UPLOAD_MAX_TOTAL,
            "Total upload size exceeds 200 MiB limit"
        );
        out.push(full);
    }
    Ok(out)
}

/// Extract readable text from HTML and paginate at 40,000 characters (`browser_read`).
pub fn paginate_readable_html(url: &str, html: &str, start: usize) -> String {
    let doc = Html::parse_document(html);
    let title = Selector::parse("title")
        .ok()
        .and_then(|s| doc.select(&s).next())
        .map(|el| {
            el.text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let root_sel = Selector::parse("article, main, [role='main']").ok();
    let body_sel = Selector::parse("body").ok();
    let root = root_sel
        .as_ref()
        .and_then(|s| doc.select(s).next())
        .or_else(|| body_sel.as_ref().and_then(|s| doc.select(s).next()));
    let body = root
        .map(|el| {
            el.text()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let full = if title.is_empty() {
        body
    } else if body.is_empty() {
        format!("# {title}")
    } else {
        format!("# {title}\n\n{body}")
    };
    let chars: Vec<char> = full.chars().collect();
    let from = start.min(chars.len());
    let end = (from + PAGE_CHARS).min(chars.len());
    let slice: String = chars[from..end].iter().collect();
    let tail = if end < chars.len() {
        format!(
            "\n\n[Characters {from}–{end} of {}. Call browser_read with start={end} to read further.]",
            chars.len()
        )
    } else {
        String::new()
    };
    let body_part = if slice.is_empty() {
        "(empty page)"
    } else {
        slice.as_str()
    };
    format!("{url}\n\n{body_part}{tail}")
}

fn crop_clamped(img: &image::DynamicImage, x: f64, y: f64, w: f64, h: f64) -> image::DynamicImage {
    let (iw, ih) = img.dimensions();
    let cx = (x.max(0.0).round() as u32).min(iw.saturating_sub(1));
    let cy = (y.max(0.0).round() as u32).min(ih.saturating_sub(1));
    let cw = (w.max(1.0).round() as u32)
        .min(iw.saturating_sub(cx))
        .max(1);
    let ch = (h.max(1.0).round() as u32)
        .min(ih.saturating_sub(cy))
        .max(1);
    img.crop_imm(cx, cy, cw, ch)
}
