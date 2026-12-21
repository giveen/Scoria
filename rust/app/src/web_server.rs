//! Native LAN web access: the Source `desktop/web-server.js` and `desktop/web-bridge.js`
//! contract. The app serves its own files with the bridge shim in front, keeps the
//! opt-in choice in `web-access.json`, and bridges browser calls over one WebSocket.
//!
//! The static rules, Origin/Host check, wire encoding, upload safety and heartbeat
//! mirror Source. Channel handlers are registered by the app; `store:*`, `web:*`,
//! `keys:write` and `web:upload` are provided here. Channels without a native handler
//! return the explicit "No handler" error, as Source does for an unregistered channel.
use anyhow::{Context, Result, ensure};
use base64::Engine;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{self, Cursor, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock, RwLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tungstenite::{
    Bytes, Message,
    handshake::server::{ErrorResponse, Request, Response},
};

use crate::store::Store;

pub const PORT: u16 = 8000;
pub const WS_PATH: &str = "/__web/ws";
pub const SHIM_PATH: &str = "/__web/shim.js";
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;
pub const MAX_HEADER: usize = 16 * 1024;
pub const MAX_UPLOAD: usize = 100 * 1024 * 1024;

const PROVIDERS: [&str; 11] = [
    "openai",
    "anthropic",
    "deepseek",
    "openrouter",
    "opencode-go",
    "opencode",
    "copilot",
    "antigravity",
    "basalt",
    "local",
    "custom",
];
const SERVE_DIRS: [&str; 4] = ["src", "whats-new", "brands", "sounds"];
const DESKTOP_FILES: [&str; 4] = ["icon.png", "icon.svg", "icon.ico", "cursor.png"];

/// Every method the Source preload exposes, by the channel behind it.
pub const CHANNELS: &[(&str, &str)] = &[
    ("quickChat.get", "quick:get"),
    ("quickChat.set", "quick:set"),
    ("quickChat.claim", "quick:claim"),
    ("notify.get", "notify:get"),
    ("notify.set", "notify:set"),
    ("notify.reply", "notify:reply"),
    ("routines.list", "routines:list"),
    ("routines.add", "routines:add"),
    ("routines.update", "routines:update"),
    ("routines.remove", "routines:remove"),
    ("routines.now", "routines:now"),
    ("routines.forget", "routines:forget"),
    ("routines.awake.get", "awake:get"),
    ("routines.awake.set", "awake:set"),
    ("calendar.get", "calendar:get"),
    ("calendar.add", "calendar:add"),
    ("calendar.update", "calendar:update"),
    ("calendar.remove", "calendar:remove"),
    ("calendar.restore", "calendar:restore"),
    ("calendar.tags", "calendar:tags"),
    ("calendar.snooze", "calendar:snooze"),
    ("calendar.feed", "calendar:feed"),
    ("calendar.feedUpdate", "calendar:feed-update"),
    ("calendar.feedRemove", "calendar:feed-remove"),
    ("calendar.feedRefresh", "calendar:feed-refresh"),
    ("calendar.import", "calendar:import"),
    ("skills.list", "skills:list"),
    ("skills.read", "skills:read"),
    ("skills.prepare", "skills:prepare"),
    ("skills.commit", "skills:commit"),
    ("skills.discard", "skills:discard"),
    ("rules.read", "rules:read"),
    ("rules.write", "rules:write"),
    ("rules.project", "rules:project"),
    ("rules.writeProject", "rules:write-project"),
    ("rules.trust", "rules:trust"),
    ("rules.claude", "rules:claude"),
    ("rules.run", "rules:run"),
    ("rules.cancel", "rules:cancel"),
    ("rules.log", "rules:log"),
    ("rules.journal", "rules:journal"),
    ("rules.file", "rules:file"),
    ("copyPath", "path:copy"),
    ("terminalAt", "path:terminal"),
    ("openPath", "path:open"),
    ("saveImage", "image:save"),
    ("readPdf", "pdf:read"),
    ("pickFolder", "folder:pick"),
    ("revealFolder", "folder:reveal"),
    ("chatsFolder", "folder:chats"),
    ("releaseFolder", "folder:release"),
    ("setTheme", "theme:set"),
    ("about", "app:about"),
    ("update.state", "update:state"),
    ("update.install", "update:install"),
    ("lang.set", "lang:set"),
    ("lang.hold", "lang:hold"),
    ("size.get", "size:get"),
    ("size.set", "size:set"),
    ("access.state", "access:state"),
    ("access.open", "access:open"),
    ("access.restart", "access:restart"),
    ("store.read", "store:read"),
    ("store.write", "store:write"),
    ("store.remove", "store:remove"),
    ("pictures.web", "pictures:web"),
    ("pictures.file", "pictures:file"),
    ("pictures.unlock", "pictures:unlock"),
    ("pictures.lock", "pictures:lock"),
    ("pictures.reseal", "pictures:reseal"),
    ("pictures.copy", "pictures:copy"),
    ("edit", "edit:do"),
    ("tools.run", "tool:run"),
    ("tools.cancel", "tool:cancel"),
    ("tools.environment", "tool:environment"),
    ("tools.guide", "tool:guide"),
    ("tools.mark", "tool:mark"),
    ("tools.changed", "tool:changed"),
    ("tools.changes", "tool:changes"),
    ("tools.ports", "tool:ports"),
    ("proof.facts", "proof:facts"),
    ("proof.project", "proof:project"),
    ("proof.glimpse", "proof:glimpse"),
    ("browser.frame", "browser:frame"),
    ("browser.create", "browser:create"),
    ("browser.call", "browser:call"),
    ("browser.info", "browser:info"),
    ("llm.models", "llm:models"),
    ("llm.account", "llm:account"),
    ("llm.speed", "llm:speed"),
    ("llm.steps", "llm:steps"),
    ("llm.image", "llm:image"),
    ("keys.write", "keys:write"),
    ("auth.login", "auth:login"),
    ("auth.cancel", "auth:cancel"),
    ("auth.logout", "auth:logout"),
    ("auth.status", "auth:status"),
    ("auth.limits", "auth:limits"),
    ("file.saveText", "file:saveText"),
    ("file.savePdf", "file:savePdf"),
    ("copilot.status", "copilot:status"),
    ("copilot.disconnect", "copilot:disconnect"),
    ("antigravity.status", "antigravity:status"),
    ("antigravity.login", "antigravity:login"),
    ("antigravity.disconnect", "antigravity:disconnect"),
    ("mcp.list", "mcp:list"),
    ("mcp.add", "mcp:add"),
    ("mcp.update", "mcp:update"),
    ("mcp.remove", "mcp:remove"),
    ("mcp.connect", "mcp:connect"),
    ("mcp.disconnect", "mcp:disconnect"),
    ("mcp.refresh", "mcp:refresh"),
    ("mcp.toggleTool", "mcp:toggle-tool"),
    ("mcp.call", "mcp:call"),
    ("mcp.cancel", "mcp:cancel"),
    ("mcp.readResource", "mcp:read-resource"),
    ("mcp.getPrompt", "mcp:get-prompt"),
    ("mcp.discover", "mcp:discover"),
    ("mcp.parseJson", "mcp:parse-json"),
    ("basalt.status", "basalt:status"),
    ("basalt.set", "basalt:set"),
    ("basalt.pickDir", "basalt:pick-dir"),
    ("basalt.pickConfig", "basalt:pick-config"),
    ("basalt.launch", "basalt:launch"),
    ("basalt.stop", "basalt:stop"),
    ("basalt.metrics", "basalt:metrics"),
    ("basalt.serverStatus", "basalt:server-status"),
    ("basalt.loadModel", "basalt:load-model"),
    ("basalt.unloadModel", "basalt:unload-model"),
    ("basalt.setVram", "basalt:set-vram"),
    ("basalt.tokenize", "basalt:tokenize"),
    ("web.set", "web:set"),
    ("web.status", "web:status"),
];

/// Fire-and-forget methods the Source preload exposes.
pub const SENDS: &[(&str, &str)] = &[
    ("quickChat.hide", "quick:hide"),
    ("quickChat.gone", "quick:gone"),
    ("quickChat.over", "quick:over"),
    ("quickChat.drag", "quick:drag"),
    ("quickChat.size", "quick:size"),
    ("quickChat.expand", "quick:expand"),
    ("quickChat.settings", "quick:settings"),
    ("quickChat.working", "quick:working"),
    ("quickChat.photo", "quick:photo"),
    ("quickChat.photoClose", "quick:photo-close"),
    ("notify.seen", "notify:seen"),
    ("routines.ready", "routines:ready"),
    ("calendar.ready", "calendar:ready"),
    ("working", "app:working"),
    ("setTitleBar", "window:titlebar"),
    ("lang.shown", "lang:shown"),
    ("browser.shown", "browser:shown"),
    ("llm.start", "llm:start"),
    ("llm.abort", "llm:abort"),
    ("size.setSplit", "size:split"),
];

/// Subscription methods the Source preload exposes.
pub const SUBS: &[(&str, &str)] = &[
    ("quickChat.onPhotoTurned", "quick:photo-turned"),
    ("quickChat.onPhotoClosed", "quick:photo-closed"),
    ("quickChat.onShown", "quick:shown"),
    ("quickChat.onAway", "quick:away"),
    ("quickChat.onClaim", "quick:claim"),
    ("quickChat.onOpen", "quick:open"),
    ("quickChat.onSettings", "quick:settings"),
    ("notify.onOpen", "notify:open"),
    ("routines.onChange", "routines:changed"),
    ("routines.onRun", "routines:run"),
    ("calendar.onChange", "calendar:changed"),
    ("calendar.onRemind", "calendar:remind"),
    ("calendar.onOpen", "calendar:open"),
    ("skills.onChange", "skills:changed"),
    ("rules.onChange", "rules:changed"),
    ("update.onState", "update:state"),
    ("size.onChange", "size:changed"),
    ("store.onChange", "store:changed"),
    ("browser.onEvent", "browser:event"),
    ("llm.onEvent", "llm:event"),
    ("mcp.onChange", "mcp:changed"),
    ("basalt.onChange", "basalt:changed"),
];

/// Snapshot embedded in the shim: the few preload reads that are synchronous.
#[derive(Clone, Default)]
pub struct ShimState {
    pub keys: Value,
    pub plaintext: bool,
}

pub type ShimProvider = Arc<dyn Fn() -> ShimState + Send + Sync>;
/// Broadcasts one event channel with JSON arguments to every connected browser page.
pub type Sink = Arc<dyn Fn(&str, Vec<Value>) + Send + Sync>;
pub type Handler = Arc<dyn Fn(&[Value], &Sink) -> Result<Value> + Send + Sync>;

/// Handler registry shared by the server and the app. A channel with no handler
/// fails with the same explicit message Source uses for an unregistered channel.
#[derive(Default)]
pub struct Bridge {
    handlers: RwLock<HashMap<String, Handler>>,
}

impl Bridge {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn register<F>(&self, channel: &str, handler: F)
    where
        F: Fn(&[Value], &Sink) -> Result<Value> + Send + Sync + 'static,
    {
        if let Ok(mut handlers) = self.handlers.write() {
            handlers.insert(channel.to_owned(), Arc::new(handler));
        }
    }
    fn get(&self, channel: &str) -> Option<Handler> {
        self.handlers
            .read()
            .ok()
            .and_then(|handlers| handlers.get(channel).cloned())
    }
    pub fn registered(&self, channel: &str) -> bool {
        self.get(channel).is_some()
    }
    pub fn channels(&self) -> Vec<String> {
        self.handlers
            .read()
            .map(|handlers| handlers.keys().cloned().collect())
            .unwrap_or_default()
    }
}

fn arg_text(args: &[Value], index: usize, name: &str) -> Result<String> {
    args.get(index)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| anyhow::anyhow!("Missing {name}"))
}

/// Register Source's `store:read`, `store:write` and `store:remove` channels.
/// Keys use the same strict key syntax as the native Store, so traversal or
/// unexpected keys are rejected before any file access.
pub fn register_store(bridge: &Bridge, store: Store) {
    let reader = store.clone();
    bridge.register("store:read", move |args, _sink| {
        let key = arg_text(args, 0, "store key")?;
        Ok(reader.read(&key)?.unwrap_or(Value::Null))
    });
    let writer = store.clone();
    bridge.register("store:write", move |args, sink| {
        let key = arg_text(args, 0, "store key")?;
        let value = args.get(1).cloned().unwrap_or(Value::Null);
        writer.write(&key, &value)?;
        sink("store:changed", vec![json!(key)]);
        Ok(Value::Null)
    });
    let remover = store;
    bridge.register("store:remove", move |args, sink| {
        let key = arg_text(args, 0, "store key")?;
        remover.remove(&key)?;
        sink("store:changed", vec![json!(key)]);
        Ok(Value::Null)
    });
}

/// Snapshot provider API keys in the shim's `keys` object and mark plaintext
/// storage when the native provider records hold them directly.
pub fn provider_shim_state(store: &Store) -> ShimState {
    let mut keys = Map::new();
    let mut plaintext = false;
    for id in PROVIDERS {
        if let Ok(Some(value)) = store.read(&format!("providers/{id}"))
            && let Some(key) = value.get("api_key").and_then(Value::as_str)
            && !key.is_empty()
        {
            keys.insert(id.to_owned(), json!(key));
            plaintext = true;
        }
    }
    ShimState {
        keys: Value::Object(keys),
        plaintext,
    }
}

/// Register `keys:write` by updating the provider record's `api_key`.
pub fn register_keys(bridge: &Bridge, store: Store) {
    bridge.register("keys:write", move |args, _sink| {
        let provider = args.first().and_then(Value::as_str).unwrap_or("");
        let key = args.get(1).and_then(Value::as_str).unwrap_or("").trim();
        if !PROVIDERS.contains(&provider) {
            return Ok(json!(false));
        }
        let record = format!("providers/{provider}");
        let Some(mut value) = store.read(&record)? else {
            return Ok(json!(false));
        };
        let Some(object) = value.as_object_mut() else {
            return Ok(json!(false));
        };
        object.insert("api_key".into(), json!(key));
        store.write(&record, &value)?;
        Ok(json!(true))
    });
}

fn platform_name() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        name => name,
    }
}

fn languages_from_env() -> Vec<String> {
    std::env::var("SCORIA_WEB_LANGUAGES")
        .unwrap_or_default()
        .split(',')
        .filter(|code| {
            !code.is_empty()
                && code
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .map(str::to_owned)
        .collect()
}

fn ordered_object(pairs: &[(&str, &str)]) -> Value {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert((*key).to_owned(), json!(value));
    }
    Value::Object(map)
}

/// Build the browser shim exactly as Source `shimCode(config)` does.
pub fn shim_code(config: &Value) -> String {
    let template = r#"(() => {
'use strict';
const CONFIG = __CONFIG__;
const CHANNELS = __CHANNELS__;
const SENDS = __SENDS__;
const SUBS = __SUBS__;
let ws = null, next = 1;
const pending = new Map(), subs = new Map(), queue = [];
const encode = value => {
 if (value instanceof Uint8Array) {
  let bin = '';
  for (let at = 0; at < value.length; at += 32768) bin += String.fromCharCode.apply(null, value.subarray(at, at + 32768));
  return { $bytes: btoa(bin) };
 }
 if (Array.isArray(value)) return value.map(encode);
 if (value && typeof value === 'object' && (Object.getPrototypeOf(value) === Object.prototype || Object.getPrototypeOf(value) === null)) {
  const out = {};
  for (const k in value) out[k] = encode(value[k]);
  return out;
 }
 return value;
};
const decode = value => {
 if (Array.isArray(value)) return value.map(decode);
 if (value && typeof value === 'object') {
  const keys = Object.keys(value);
  if (keys.length === 1 && keys[0] === '$bytes') {
   const bin = atob(value.$bytes), out = new Uint8Array(bin.length);
   for (let k = 0; k < bin.length; k++) out[k] = bin.charCodeAt(k);
   return out;
  }
  const out = {};
  for (const k in value) out[k] = decode(value[k]);
  return out;
 }
 return value;
};
const raw = message => { try { if (ws && ws.readyState === 1) ws.send(JSON.stringify(message)); else queue.push(message); } catch {} };
const invoke = (channel, args) => new Promise((resolve, reject) => {
 const id = next++;
 pending.set(id, { resolve, reject });
 raw({ t: 'invoke', id, channel, args: args.map(encode) });
});
const send = (channel, args) => raw({ t: 'send', channel, args: args.map(encode) });
function connect() {
 try { ws = new WebSocket('ws://' + location.host + '__WS_PATH__'); } catch { setTimeout(connect, 1500); return; }
 ws.onopen = () => { while (queue.length) { try { ws.send(JSON.stringify(queue.shift())); } catch { break; } } };
 ws.onmessage = event => {
  let message;
  try { message = JSON.parse(event.data); } catch { return; }
  if (message.t === 'result') {
   const waiter = pending.get(message.id);
   if (!waiter) return;
   pending.delete(message.id);
   if (message.ok) waiter.resolve(decode(message.value));
   else waiter.reject(new Error(message.message || 'The app could not do that'));
  } else if (message.t === 'event') {
   const set = subs.get(message.channel);
   if (set) for (const callback of [...set]) { try { callback(...(message.args || []).map(decode)); } catch {} }
  }
 };
 ws.onclose = () => {
  for (const waiter of pending.values()) waiter.reject(new Error('The connection to the app was lost'));
  pending.clear();
  setTimeout(connect, 1500);
 };
 ws.onerror = () => { try { ws.close(); } catch {} };
}
connect();
const root = { desktop: true, platform: CONFIG.platform, glass: false, languages: CONFIG.languages || [], quick: false, quickRoom: null, webClient: true };
const put = (path, fn) => {
 const parts = path.split('.');
 let node = root;
 for (const part of parts.slice(0, -1)) node = node[part] || (node[part] = {});
 node[parts[parts.length - 1]] = fn;
};
for (const path in CHANNELS) put(path, (...args) => invoke(CHANNELS[path], args));
for (const path in SENDS) put(path, (...args) => send(SENDS[path], args));
for (const path in SUBS) put(path, callback => {
 const channel = SUBS[path];
 if (!subs.has(channel)) subs.set(channel, new Set());
 subs.get(channel).add(callback);
});
put('keys.read', () => CONFIG.keys);
put('keys.plaintext', () => CONFIG.plaintext);
put('keys.write', async (provider, key) => { const reply = await invoke('keys:write', [provider, key]); CONFIG.keys[provider] = key; return reply; });
put('size.setSplit', value => { CONFIG.split = !!value; send('size:split', [!!value]); return CONFIG.split; });
put('pathOf', () => '');
put('webUpload', (name, bytes) => invoke('web:upload', [name, bytes]));
window.openghost = root;
})();
"#;
    template
        .replace("__CONFIG__", &config.to_string())
        .replace("__CHANNELS__", &ordered_object(CHANNELS).to_string())
        .replace("__SENDS__", &ordered_object(SENDS).to_string())
        .replace("__SUBS__", &ordered_object(SUBS).to_string())
        .replace("__WS_PATH__", WS_PATH)
}

const MIME: &[(&str, &str)] = &[
    (".html", "text/html; charset=utf-8"),
    (".js", "text/javascript; charset=utf-8"),
    (".css", "text/css; charset=utf-8"),
    (".json", "application/json"),
    (".png", "image/png"),
    (".svg", "image/svg+xml"),
    (".ico", "image/x-icon"),
    (".webp", "image/webp"),
    (".jpg", "image/jpeg"),
    (".jpeg", "image/jpeg"),
    (".gif", "image/gif"),
    (".woff2", "font/woff2"),
    (".woff", "font/woff"),
    (".mp3", "audio/mpeg"),
    (".wav", "audio/wav"),
    (".ogg", "audio/ogg"),
];

fn mime_for(path: &Path) -> &'static str {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    MIME.iter()
        .find(|(extension, _)| name.ends_with(extension))
        .map(|(_, mime)| *mime)
        .unwrap_or("application/octet-stream")
}

/// Source `servePath`: the only paths the bridge serves. Traversal components,
/// hidden main-process files and anything outside the allow list return `None`.
pub fn serve_path(root: &Path, pathname: &str) -> Option<PathBuf> {
    let decoded = percent_encoding::percent_decode_str(pathname)
        .decode_utf8()
        .ok()?;
    if decoded.contains('\0') || decoded.contains('\\') {
        return None;
    }
    let rel = decoded.trim_start_matches('/');
    if rel.is_empty() || rel == "index.html" {
        return Some(root.join("index.html"));
    }
    if rel == "favicon.ico" {
        return Some(root.join("desktop").join("icon.png"));
    }
    if rel == "quick-photo.html" {
        return Some(root.join(rel));
    }
    let parts: Vec<&str> = rel.split('/').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || *part == "." || *part == "..")
    {
        return None;
    }
    if parts[0] == "desktop" {
        if parts.len() == 2 && DESKTOP_FILES.contains(&parts[1]) {
            return Some(root.join("desktop").join(parts[1]));
        }
        return None;
    }
    if !SERVE_DIRS.contains(&parts[0]) {
        return None;
    }
    Some(
        parts
            .iter()
            .fold(root.to_path_buf(), |path, part| path.join(part)),
    )
}

/// Source `lanAddress(port)`: prefer private LAN ranges, then other addresses.
pub fn lan_address(ips: &[Ipv4Addr], port: u16) -> Option<String> {
    let mut seen: Vec<(u8, usize, Ipv4Addr)> = ips
        .iter()
        .enumerate()
        .map(|(index, ip)| {
            let octets = ip.octets();
            let score = if octets[0] == 192 && octets[1] == 168 {
                0
            } else if octets[0] == 10 {
                1
            } else if octets[0] == 172 && (16..=31).contains(&octets[1]) {
                2
            } else {
                3
            };
            (score, index, *ip)
        })
        .collect();
    seen.sort();
    seen.first().map(|(_, _, ip)| format!("http://{ip}:{port}"))
}

/// Enumerate local IPv4 addresses for the LAN address status.
pub fn local_ipv4() -> Vec<Ipv4Addr> {
    #[cfg(unix)]
    {
        if let Ok(addresses) = nix::ifaddrs::getifaddrs() {
            let mut out = Vec::new();
            for address in addresses {
                if let Some(ip) = address
                    .address
                    .and_then(|address| address.as_sockaddr_in().map(|sock| sock.ip()))
                {
                    out.push(ip);
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
    }
    // Fallback that sends no packets: the OS picks the route source address.
    if let Ok(socket) = UdpSocket::bind("0.0.0.0:0")
        && socket.connect("192.0.2.1:80").is_ok()
        && let Ok(local) = socket.local_addr()
        && let std::net::IpAddr::V4(ip) = local.ip()
    {
        return vec![ip];
    }
    Vec::new()
}

/// Best-effort Source application root: env override, then the binary's
/// ancestors, then the working directory's ancestors.
pub fn web_root() -> PathBuf {
    let page_at = |path: &Path| -> Option<PathBuf> {
        if path.join("index.html").is_file() {
            Some(path.to_path_buf())
        } else if path.join("web/index.html").is_file() {
            Some(path.join("web"))
        } else {
            None
        }
    };
    if let Ok(root) = std::env::var("SCORIA_WEB_ROOT")
        && let Some(found) = page_at(Path::new(&root))
    {
        return found;
    }
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(8) {
            if let Some(found) = page_at(ancestor) {
                return found;
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        for ancestor in cwd.ancestors().take(6) {
            if let Some(found) = page_at(ancestor) {
                return found;
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

struct Shared {
    root: PathBuf,
    profile: PathBuf,
    bridge: Arc<Bridge>,
    shim: ShimProvider,
    languages: Vec<String>,
    clients: Mutex<HashMap<u64, mpsc::Sender<Message>>>,
    next_client: AtomicU64,
    intervals: Mutex<(Duration, Duration)>,
    core: OnceLock<Weak<WebCore>>,
}

impl Shared {
    fn broadcast(&self, channel: &str, args: Vec<Value>) {
        if channel.starts_with("quick:") {
            return;
        }
        let message =
            Message::text(json!({"t": "event", "channel": channel, "args": args}).to_string());
        if let Ok(clients) = self.clients.lock() {
            for client in clients.values() {
                let _ = client.send(message.clone());
            }
        }
    }
    fn intervals(&self) -> (Duration, Duration) {
        self.intervals
            .lock()
            .map(|value| *value)
            .unwrap_or((Duration::from_secs(30), Duration::from_secs(75)))
    }
}

struct Inner {
    enabled: bool,
    bound_port: Option<u16>,
    lan: Option<String>,
    stop: Option<Arc<AtomicBool>>,
    thread: Option<JoinHandle<()>>,
}

struct WebCore {
    shared: Arc<Shared>,
    inner: Mutex<Inner>,
    file: PathBuf,
    default_port: u16,
    override_port: Option<u16>,
    saved_port: Option<u16>,
}

fn read_saved(file: &Path) -> (bool, Option<u16>) {
    let Ok(text) = fs::read_to_string(file) else {
        return (false, None);
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return (false, None);
    };
    let enabled = value
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let port = value
        .get("port")
        .and_then(Value::as_u64)
        .filter(|port| *port > 0 && *port <= u16::MAX as u64)
        .map(|port| port as u16);
    (enabled, port)
}

impl WebCore {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
    fn persist(&self, inner: &Inner) {
        let body = json!({"enabled": inner.enabled, "port": self.default_port});
        if let Some(parent) = self.file.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let temporary = self.file.with_extension("json.tmp");
        if fs::write(&temporary, body.to_string()).is_ok() {
            let _ = fs::rename(&temporary, &self.file);
        }
    }
    fn status(&self) -> Value {
        let inner = self.lock();
        let running = inner.thread.is_some();
        let port = inner.bound_port.unwrap_or(self.default_port);
        json!({
            "enabled": inner.enabled,
            "running": running,
            "port": port,
            "address": if running { inner.lan.clone() } else { None },
        })
    }
    fn start(&self, listen_port: u16) -> Result<()> {
        {
            let inner = self.lock();
            if inner.thread.is_some() {
                return Ok(());
            }
        }
        ensure!(
            self.shared.root.join("index.html").is_file(),
            "The web app files were not found"
        );
        let listener = TcpListener::bind(("0.0.0.0", listen_port))
            .with_context(|| format!("Listen on port {listen_port}"))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let lan = lan_address(&local_ipv4(), port);
        let stop = Arc::new(AtomicBool::new(false));
        let shared = self.shared.clone();
        let run = stop.clone();
        let thread = thread::spawn(move || accept_loop(listener, shared, run));
        let mut inner = self.lock();
        inner.bound_port = Some(port);
        inner.lan = lan;
        inner.stop = Some(stop);
        inner.thread = Some(thread);
        Ok(())
    }
    fn stop(&self) {
        let (stop, thread) = {
            let mut inner = self.lock();
            let stop = inner.stop.take();
            let thread = inner.thread.take();
            inner.bound_port = None;
            inner.lan = None;
            if let Ok(mut clients) = self.shared.clients.lock() {
                clients.clear();
            }
            (stop, thread)
        };
        if let Some(stop) = stop {
            stop.store(true, Ordering::Release);
        }
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
    fn set_enabled(&self, on: bool) -> Result<Value> {
        {
            let mut inner = self.lock();
            inner.enabled = on;
            self.persist(&inner);
        }
        if on {
            if let Err(error) = self.start(self.default_port) {
                let mut inner = self.lock();
                inner.enabled = false;
                self.persist(&inner);
                return Err(error);
            }
        } else {
            self.stop();
        }
        Ok(self.status())
    }
    fn start_if_enabled(&self) -> Result<Value> {
        let (saved_enabled, _) = read_saved(&self.file);
        if saved_enabled {
            {
                let mut inner = self.lock();
                inner.enabled = true;
            }
            let wanted = self
                .override_port
                .or(self.saved_port)
                .unwrap_or(self.default_port);
            self.start(wanted)?;
        }
        Ok(self.status())
    }
    fn upload(&self, args: &[Value]) -> Value {
        let name = args.first().and_then(Value::as_str).unwrap_or("upload");
        let Some(bytes) = args
            .get(1)
            .and_then(|value| value.get("$bytes"))
            .and_then(Value::as_str)
            .and_then(|encoded| {
                base64::engine::general_purpose::STANDARD
                    .decode(encoded)
                    .ok()
            })
        else {
            return json!("");
        };
        if bytes.is_empty() || bytes.len() > MAX_UPLOAD {
            return json!("");
        }
        let base = name
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or("upload")
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() || "._- ".contains(character) {
                    character
                } else {
                    '_'
                }
            })
            .take(120)
            .collect::<String>();
        let safe = if base.is_empty() {
            "upload".to_owned()
        } else {
            base
        };
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let directory = self.shared.profile.join("web-uploads");
        if fs::create_dir_all(&directory).is_err() {
            return json!("");
        }
        let path = directory.join(format!("{stamp}-{safe}"));
        match fs::write(&path, bytes) {
            Ok(()) => json!(path.to_string_lossy()),
            Err(_) => json!(""),
        }
    }
    fn invoke(&self, channel: &str, args: &[Value]) -> Result<Value> {
        match channel {
            "web:status" => return Ok(self.status()),
            "web:set" => {
                let enabled = args
                    .first()
                    .and_then(|value| value.get("enabled"))
                    .map(|value| {
                        !(value.is_null()
                            || value == &json!(false)
                            || value == &json!(0)
                            || value == &json!(""))
                    })
                    .unwrap_or(false);
                return self.set_enabled(enabled);
            }
            "web:upload" => return Ok(self.upload(args)),
            _ => {}
        }
        let handler = self
            .shared
            .bridge
            .get(channel)
            .ok_or_else(|| anyhow::anyhow!("No handler for {channel}"))?;
        let shared = self.shared.clone();
        let sink: Sink = Arc::new(move |channel: &str, args: Vec<Value>| {
            shared.broadcast(channel, args);
        });
        handler(args, &sink)
    }
}

impl Drop for WebCore {
    fn drop(&mut self) {
        let (stop, thread) = {
            let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            let stop = inner.stop.take();
            let thread = inner.thread.take();
            if let Ok(mut clients) = self.shared.clients.lock() {
                clients.clear();
            }
            (stop, thread)
        };
        if let Some(stop) = stop {
            stop.store(true, Ordering::Release);
        }
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

/// Native LAN web server service. Cloneable by reference; drop stops the server.
pub struct WebServer {
    core: Arc<WebCore>,
}

impl WebServer {
    pub fn new(root: PathBuf, profile: PathBuf, bridge: Arc<Bridge>, shim: ShimProvider) -> Self {
        let env_port = std::env::var("SCORIA_WEB_PORT")
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|port| *port > 0);
        Self::build(
            root,
            profile,
            bridge,
            shim,
            env_port.unwrap_or(PORT),
            env_port,
        )
    }
    /// Explicit default port for tests and embedded use. Zero asks the OS for a
    /// free port and is not persisted as a preferred override.
    pub fn new_with_port(
        root: PathBuf,
        profile: PathBuf,
        bridge: Arc<Bridge>,
        shim: ShimProvider,
        port: u16,
    ) -> Self {
        Self::build(
            root,
            profile,
            bridge,
            shim,
            port,
            Some(port).filter(|port| *port > 0),
        )
    }
    fn build(
        root: PathBuf,
        profile: PathBuf,
        bridge: Arc<Bridge>,
        shim: ShimProvider,
        default_port: u16,
        override_port: Option<u16>,
    ) -> Self {
        let file = profile.join("web-access.json");
        let (enabled, saved_port) = read_saved(&file);
        let shared = Arc::new(Shared {
            root,
            profile,
            bridge,
            shim,
            languages: languages_from_env(),
            clients: Mutex::new(HashMap::new()),
            next_client: AtomicU64::new(0),
            intervals: Mutex::new((Duration::from_secs(30), Duration::from_secs(75))),
            core: OnceLock::new(),
        });
        let core = Arc::new(WebCore {
            shared: shared.clone(),
            inner: Mutex::new(Inner {
                enabled,
                bound_port: None,
                lan: None,
                stop: None,
                thread: None,
            }),
            file,
            default_port,
            override_port,
            saved_port,
        });
        let _ = shared.core.set(Arc::downgrade(&core));
        Self { core }
    }
    pub fn set_intervals(&self, heartbeat: Duration, stale: Duration) {
        if let Ok(mut intervals) = self.core.shared.intervals.lock() {
            *intervals = (heartbeat, stale);
        }
    }
    pub fn status(&self) -> Value {
        self.core.status()
    }
    pub fn set_enabled(&self, on: bool) -> Result<Value> {
        self.core.set_enabled(on)
    }
    pub fn start_if_enabled(&self) -> Result<Value> {
        self.core.start_if_enabled()
    }
    pub fn stop(&self) {
        self.core.stop();
    }
    pub fn shim_snapshot(&self) -> String {
        let state = (self.core.shared.shim)();
        let keys = if state.keys.is_object() {
            state.keys
        } else {
            json!({})
        };
        shim_code(&json!({
            "platform": platform_name(),
            "languages": self.core.shared.languages,
            "keys": keys,
            "plaintext": state.plaintext,
            "split": false,
        }))
    }
}

fn accept_loop(listener: TcpListener, shared: Arc<Shared>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_nodelay(true);
                let shared = shared.clone();
                let stop = stop.clone();
                thread::spawn(move || {
                    let _ = handle_connection(stream, shared, stop);
                });
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break,
        }
    }
}

struct RequestHead {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    raw: Vec<u8>,
}

fn read_request(stream: &mut TcpStream) -> io::Result<Option<RequestHead>> {
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }
        if buffer.len() >= MAX_HEADER {
            return Ok(None);
        }
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let text = String::from_utf8_lossy(&buffer[..end]);
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_ascii_uppercase();
    let target = parts.next().unwrap_or("").to_owned();
    let _version = parts.next().unwrap_or("");
    if method.is_empty() || target.is_empty() {
        return Ok(None);
    }
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    Ok(Some(RequestHead {
        method,
        target,
        headers,
        raw: buffer,
    }))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        500 => "Internal Server Error",
        _ => "Error",
    }
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(&str, String)],
    body: &[u8],
    head_only: bool,
) -> io::Result<()> {
    let mut output = format!("HTTP/1.1 {status} {}\r\n", reason(status));
    for (name, value) in headers {
        output.push_str(&format!("{name}: {value}\r\n"));
    }
    output.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    ));
    stream.write_all(output.as_bytes())?;
    if !head_only {
        stream.write_all(body)?;
    }
    stream.flush()
}

fn simple_response(stream: &mut TcpStream, status: u16, head_only: bool) {
    if status == 405 {
        let _ = write_response(
            stream,
            status,
            &[("Content-Length", "0".into())],
            b"",
            head_only,
        );
    } else {
        let _ = write_response(stream, status, &[], b"", head_only);
    }
}

fn valid_ws_request(request: &Request) -> bool {
    if request.uri().path() != WS_PATH {
        return false;
    }
    let key = request
        .headers()
        .get("sec-websocket-key")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    if key.is_empty() {
        return false;
    }
    if let Some(origin) = request
        .headers()
        .get("origin")
        .and_then(|value| value.to_str().ok())
    {
        let host = request
            .headers()
            .get("host")
            .and_then(|value| value.to_str().ok())
            .unwrap_or("");
        let Some(origin_host) = origin_host(origin) else {
            return false;
        };
        if !origin_host.eq_ignore_ascii_case(host) {
            return false;
        }
    }
    true
}

fn origin_host(origin: &str) -> Option<&str> {
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        None
    } else {
        Some(authority)
    }
}

fn rejection(status: u16) -> ErrorResponse {
    tungstenite::http::Response::builder()
        .status(status)
        .body(Some(reason(status).to_owned()))
        .unwrap_or_else(|_| tungstenite::http::Response::new(Some("Rejected".to_owned())))
}

struct Prefixed<T> {
    prefix: Cursor<Vec<u8>>,
    inner: T,
}

impl<T: Read> Read for Prefixed<T> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.prefix.read(buffer)?;
        if read > 0 {
            Ok(read)
        } else {
            self.inner.read(buffer)
        }
    }
}

impl<T: Write> Write for Prefixed<T> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.inner.write(buffer)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

fn handle_connection(
    mut stream: TcpStream,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
) -> io::Result<()> {
    let Some(head) = read_request(&mut stream)? else {
        simple_response(&mut stream, 400, false);
        return Ok(());
    };
    let pathname = head.target.split('?').next().unwrap_or("").to_owned();
    let upgrade = head
        .headers
        .get("upgrade")
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    if upgrade && pathname == WS_PATH {
        let key = head
            .headers
            .get("sec-websocket-key")
            .map(|value| !value.is_empty())
            .unwrap_or(false);
        let origin_ok = match head.headers.get("origin") {
            Some(origin) => head
                .headers
                .get("host")
                .and_then(|host| {
                    origin_host(origin).map(|host_of| host_of.eq_ignore_ascii_case(host))
                })
                .unwrap_or(false),
            None => true,
        };
        if !key || !origin_ok {
            return write_response(&mut stream, 403, &[], b"", false);
        }
        stream.set_read_timeout(Some(Duration::from_millis(100)))?;
        let prefixed = Prefixed {
            prefix: Cursor::new(head.raw),
            inner: stream,
        };
        let socket = tungstenite::accept_hdr(prefixed, |request: &Request, response: Response| {
            if valid_ws_request(request) {
                Ok(response)
            } else {
                Err(rejection(403))
            }
        });
        if let Ok(socket) = socket {
            serve_websocket(socket, shared, stop);
        }
        return Ok(());
    }
    serve_http(&mut stream, &shared, &head, &pathname)
}

fn serve_http(
    stream: &mut TcpStream,
    shared: &Shared,
    head: &RequestHead,
    pathname: &str,
) -> io::Result<()> {
    if head.method != "GET" && head.method != "HEAD" {
        return write_response(stream, 405, &[("Content-Length", "0".into())], b"", false);
    }
    let head_only = head.method == "HEAD";
    if pathname == SHIM_PATH {
        let state = (shared.shim)();
        let keys = if state.keys.is_object() {
            state.keys
        } else {
            json!({})
        };
        let code = shim_code(&json!({
            "platform": platform_name(),
            "languages": shared.languages,
            "keys": keys,
            "plaintext": state.plaintext,
            "split": false,
        }));
        return write_response(
            stream,
            200,
            &[
                ("Content-Type", "text/javascript; charset=utf-8".into()),
                ("Cache-Control", "no-store".into()),
                ("X-Content-Type-Options", "nosniff".into()),
            ],
            code.as_bytes(),
            head_only,
        );
    }
    let Some(candidate) = serve_path(&shared.root, pathname) else {
        return write_response(stream, 404, &[], b"", false);
    };
    let Ok(real_root) = fs::canonicalize(&shared.root) else {
        return write_response(stream, 404, &[], b"", false);
    };
    let Ok(real) = fs::canonicalize(&candidate) else {
        return write_response(stream, 404, &[], b"", false);
    };
    if !real.starts_with(&real_root) || !real.is_file() {
        return write_response(stream, 404, &[], b"", false);
    }
    let is_index = real.file_name().and_then(|name| name.to_str()) == Some("index.html");
    let body = if is_index {
        let Ok(text) = fs::read_to_string(&real) else {
            return write_response(stream, 404, &[], b"", false);
        };
        let tag = format!("<script src=\"{SHIM_PATH}\"></script>\n  ");
        let patched = match text.find("<script src=\"src/") {
            Some(at) => format!("{}{}{}", &text[..at], tag, &text[at..]),
            None => text,
        };
        patched.into_bytes()
    } else {
        fs::read(&real).unwrap_or_default()
    };
    write_response(
        stream,
        200,
        &[
            ("Content-Type", mime_for(&real).into()),
            ("Cache-Control", "no-cache".into()),
            ("X-Content-Type-Options", "nosniff".into()),
        ],
        &body,
        head_only,
    )
}

fn serve_websocket<S: Read + Write>(
    mut socket: tungstenite::WebSocket<S>,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
) {
    let id = shared.next_client.fetch_add(1, Ordering::AcqRel) + 1;
    let (sender, receiver) = mpsc::channel::<Message>();
    if let Ok(mut clients) = shared.clients.lock() {
        clients.insert(id, sender.clone());
    }
    let (heartbeat, stale) = shared.intervals();
    let mut last_seen = Instant::now();
    let mut last_ping = Instant::now();
    loop {
        if stop.load(Ordering::Acquire) {
            break;
        }
        loop {
            match receiver.try_recv() {
                Ok(message) => {
                    if socket.send(message).is_err() {
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let _ = socket.close(None);
                    if let Ok(mut clients) = shared.clients.lock() {
                        clients.remove(&id);
                    }
                    return;
                }
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                last_seen = Instant::now();
                match shared.core.get().and_then(Weak::upgrade) {
                    Some(core) => handle_text(&core, text.as_str(), &sender),
                    None => break,
                }
            }
            Ok(Message::Binary(_)) => last_seen = Instant::now(),
            Ok(Message::Ping(_) | Message::Pong(_)) => last_seen = Instant::now(),
            Ok(Message::Close(_)) => break,
            Ok(Message::Frame(_)) => {}
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) => {}
            Err(_) => break,
        }
        let now = Instant::now();
        if now.duration_since(last_seen) > stale {
            break;
        }
        if now.duration_since(last_ping) > heartbeat {
            if socket.send(Message::Ping(Bytes::new())).is_err() {
                break;
            }
            last_ping = now;
        }
    }
    let _ = socket.close(None);
    if let Ok(mut clients) = shared.clients.lock() {
        clients.remove(&id);
    }
}

fn handle_text(core: &Arc<WebCore>, text: &str, sender: &mpsc::Sender<Message>) {
    let Ok(message) = serde_json::from_str::<Value>(text) else {
        return;
    };
    let kind = message.get("t").and_then(Value::as_str).unwrap_or("");
    let channel = message
        .get("channel")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let args = message
        .get("args")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    match kind {
        "invoke" => {
            let id = message.get("id").cloned().unwrap_or(Value::Null);
            let core = core.clone();
            let sender = sender.clone();
            thread::spawn(move || {
                let reply = match core.invoke(&channel, &args) {
                    Ok(value) => json!({"t": "result", "id": id, "ok": true, "value": value}),
                    Err(error) => {
                        json!({"t": "result", "id": id, "ok": false, "message": error.to_string()})
                    }
                };
                let _ = sender.send(Message::text(reply.to_string()));
            });
        }
        "send" => {
            let core = core.clone();
            thread::spawn(move || {
                let _ = core.invoke(&channel, &args);
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_address_prefers_private_ranges_in_source_order() {
        let ips = [
            Ipv4Addr::new(8, 8, 8, 8),
            Ipv4Addr::new(172, 16, 0, 2),
            Ipv4Addr::new(10, 0, 0, 5),
            Ipv4Addr::new(192, 168, 1, 9),
        ];
        assert_eq!(
            lan_address(&ips, 8000).as_deref(),
            Some("http://192.168.1.9:8000")
        );
        assert_eq!(
            lan_address(&ips[..3], 8000).as_deref(),
            Some("http://10.0.0.5:8000")
        );
        assert_eq!(lan_address(&[], 8000), None);
    }

    #[test]
    fn origin_host_matches_source_url_host() {
        assert_eq!(origin_host("http://127.0.0.1:8000"), Some("127.0.0.1:8000"));
        assert_eq!(
            origin_host("https://example.test/path"),
            Some("example.test")
        );
        assert_eq!(origin_host("null"), None);
        assert_eq!(origin_host("http://user@evil.test"), None);
    }
}
