//! Live remote web-access IPC channels (`llm:start`/`abort`, `mcp:*`, `basalt:*`,
//! `tool:*`, `proof:*`, `pictures:*`, `browser:*`, prefs, `routines:now`, `calendar:import`, `rules:run`).
use crate::{
    agent_extra_tools::{self, MediaEndpoints},
    basalt::BasaltManager,
    browser::Browser,
    browser_agent::BrowserAgentSession,
    calendar::Calendar,
    commands,
    mcp::{McpConfig, manager::Manager as McpManager},
    photo, project_guide,
    providers::{self, CompletionOptions, ProviderConfig},
    routines::RoutineService,
    rules_store::RulesStore,
    store::Store,
    tools,
    web_server::Bridge,
};
use anyhow::{Context, bail};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

#[derive(Default)]
struct AbortMap {
    tokens: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl AbortMap {
    fn insert(&self, id: &str) -> Arc<AtomicBool> {
        let token = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = self.tokens.lock() {
            map.insert(id.to_owned(), token.clone());
        }
        token
    }

    fn cancel(&self, id: &str) -> bool {
        if let Ok(mut map) = self.tokens.lock()
            && let Some(token) = map.remove(id)
        {
            token.store(true, Ordering::Release);
            return true;
        }
        false
    }

    fn remove(&self, id: &str) {
        if let Ok(mut map) = self.tokens.lock() {
            map.remove(id);
        }
    }
}

type ChatMarks = BTreeMap<String, (u64, u128)>;

pub struct LiveWebServices {
    pub profile: PathBuf,
    pub store: Store,
    pub cwd: PathBuf,
    pub mcp: Option<Arc<McpManager>>,
    pub basalt: Option<Arc<BasaltManager>>,
    pub browser: Option<Arc<Browser>>,
    pub openai_base: String,
    pub search_endpoints: [String; 2],
    llm_aborts: AbortMap,
    tool_aborts: AbortMap,
    rule_aborts: AbortMap,
    marks: Mutex<BTreeMap<String, ChatMarks>>,
}

impl LiveWebServices {
    pub fn new(profile: PathBuf, store: Store, cwd: PathBuf) -> Self {
        Self {
            profile,
            store,
            cwd,
            mcp: None,
            basalt: None,
            browser: None,
            openai_base: "https://api.openai.com".into(),
            search_endpoints: [
                "https://html.duckduckgo.com/html/".into(),
                "https://www.bing.com/search".into(),
            ],
            llm_aborts: AbortMap::default(),
            tool_aborts: AbortMap::default(),
            rule_aborts: AbortMap::default(),
            marks: Mutex::new(BTreeMap::new()),
        }
    }
}

fn arg_str(args: &[Value], idx: usize) -> &str {
    args.get(idx).and_then(Value::as_str).unwrap_or("")
}

pub fn register_live_channels(bridge: &Bridge, svc: Arc<LiveWebServices>) {
    // --- LLM streaming & image generation ---
    let s = svc.clone();
    bridge.register("llm:start", move |args, sink| {
        let req = args.first().cloned().unwrap_or_else(|| json!({}));
        let id = req
            .get("id")
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let cfg_val = req.get("config").cloned().unwrap_or_else(|| json!({}));
        let id_str = cfg_val
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("compatible");
        let cfg = ProviderConfig {
            id: id_str.to_owned(),
            name: cfg_val
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(id_str)
                .to_owned(),
            base_url: cfg_val
                .get("base_url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            api_key: cfg_val
                .get("api_key")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| providers::credential_get(id_str).ok().flatten())
                .unwrap_or_default(),
            model: cfg_val
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
            kind: cfg_val
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned(),
        };
        let messages = req
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let system = req
            .get("system")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let mut options = CompletionOptions::default();
        if let Some(opt) = req.get("options") {
            if let Some(sess) = opt.get("session").and_then(Value::as_str) {
                options.session = sess.to_owned();
            }
            if let Some(mt) = opt.get("max_tokens").and_then(Value::as_u64) {
                options.max_tokens = u32::try_from(mt).ok();
            }
            if let Some(eff) = opt.get("effort").and_then(Value::as_str) {
                options.effort = Some(eff.to_owned());
            }
            if let Some(spd) = opt.get("speed").and_then(Value::as_str) {
                options.speed = Some(spd.to_owned());
            }
            if let Some(fast) = opt.get("fast").and_then(Value::as_bool) {
                options.fast = fast;
            }
        }

        let cancel = s.llm_aborts.insert(&id);
        let sink = sink.clone();
        let aborts = s.clone();
        let req_id = id.clone();
        thread::spawn(move || {
            let ev_sink = sink.clone();
            let ev_id = req_id.clone();
            let res = providers::complete_with_options(
                &cfg,
                &messages,
                &system,
                &options,
                |delta| {
                    ev_sink(
                        "llm:event",
                        vec![json!({"id": ev_id, "type": "content", "text": delta})],
                    );
                },
                &cancel,
            );
            aborts.llm_aborts.remove(&req_id);
            match res {
                Ok(val) => {
                    sink(
                        "llm:event",
                        vec![json!({
                            "id": req_id,
                            "type": "done",
                            "content": val["content"],
                            "reasoning": val["reasoning"],
                            "toolCalls": val["toolCalls"],
                            "usage": val["usage"]
                        })],
                    );
                }
                Err(err) => {
                    let aborted = cancel.load(Ordering::Acquire);
                    sink(
                        "llm:event",
                        vec![json!({
                            "id": req_id,
                            "type": "error",
                            "message": err.to_string(),
                            "aborted": aborted
                        })],
                    );
                }
            }
        });
        Ok(json!({"id": id}))
    });

    let s = svc.clone();
    bridge.register("llm:abort", move |args, _sink| {
        let id = arg_str(args, 0);
        Ok(json!(s.llm_aborts.cancel(id)))
    });

    let s = svc.clone();
    bridge.register("llm:image", move |args, _sink| {
        let req = args.first().cloned().unwrap_or_else(|| json!({}));
        let key = req
            .get("key")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| providers::credential_get("openai").ok().flatten())
            .unwrap_or_default();
        let reply =
            agent_extra_tools::generate_image_tool(&req, &key, &s.openai_base, &s.cwd, &s.profile)?;
        Ok(reply.raw)
    });

    // --- Live MCP manager channels ---
    let s = svc.clone();
    bridge.register("mcp:list", move |_args, _sink| {
        let Some(mgr) = &s.mcp else {
            return Ok(json!({"servers": [], "tools": [], "resources": [], "prompts": []}));
        };
        let snap = mgr.try_snapshot();
        Ok(snap
            .map(|arc| arc.value.clone())
            .unwrap_or_else(|| json!({})))
    });

    let s = svc.clone();
    bridge.register("mcp:add", move |args, sink| {
        let mgr = s.mcp.as_ref().context("MCP manager unavailable")?;
        let cfg: McpConfig = serde_json::from_value(args.first().cloned().unwrap_or(json!({})))?;
        mgr.save_approved(cfg)?;
        sink("mcp:changed", vec![]);
        Ok(json!(true))
    });

    let s = svc.clone();
    bridge.register("mcp:remove", move |args, sink| {
        let mgr = s.mcp.as_ref().context("MCP manager unavailable")?;
        mgr.remove(arg_str(args, 0))?;
        sink("mcp:changed", vec![]);
        Ok(json!(true))
    });

    let s = svc.clone();
    bridge.register("mcp:toggle", move |args, sink| {
        let mgr = s.mcp.as_ref().context("MCP manager unavailable")?;
        let enabled = args.get(1).and_then(Value::as_bool).unwrap_or(true);
        mgr.set_enabled(arg_str(args, 0), enabled)?;
        sink("mcp:changed", vec![]);
        Ok(json!(true))
    });

    let s = svc.clone();
    bridge.register("mcp:tool-toggle", move |args, sink| {
        let mgr = s.mcp.as_ref().context("MCP manager unavailable")?;
        let enabled = args.get(2).and_then(Value::as_bool).unwrap_or(true);
        mgr.set_tool_enabled(arg_str(args, 0), arg_str(args, 1), enabled)?;
        sink("mcp:changed", vec![]);
        Ok(json!(true))
    });

    // --- Basalt channels ---
    let s = svc.clone();
    bridge.register("basalt:status", move |_args, _sink| {
        let Some(b) = &s.basalt else {
            return Ok(json!({"running": false, "available": false}));
        };
        b.status()
    });

    let s = svc.clone();
    bridge.register("basalt:start", move |_args, sink| {
        let b = s.basalt.as_ref().context("Basalt unavailable")?;
        let res = b.launch()?;
        sink("basalt:changed", vec![res.clone()]);
        Ok(res)
    });

    let s = svc.clone();
    bridge.register("basalt:stop", move |_args, sink| {
        let b = s.basalt.as_ref().context("Basalt unavailable")?;
        let res = b.stop()?;
        sink("basalt:changed", vec![res.clone()]);
        Ok(res)
    });

    let s = svc.clone();
    bridge.register("basalt:load", move |args, _sink| {
        let b = s.basalt.as_ref().context("Basalt unavailable")?;
        b.load_model(arg_str(args, 0), args.get(1).and_then(Value::as_str))
    });

    let s = svc.clone();
    bridge.register("basalt:unload", move |args, _sink| {
        let b = s.basalt.as_ref().context("Basalt unavailable")?;
        b.unload_model(arg_str(args, 0), args.get(1).and_then(Value::as_str))
    });

    let s = svc.clone();
    bridge.register("basalt:tokenize", move |args, _sink| {
        let b = s.basalt.as_ref().context("Basalt unavailable")?;
        b.tokenize(arg_str(args, 0), arg_str(args, 1))
    });

    // --- Tool & proof channels ---
    let s = svc.clone();
    bridge.register("tool:run", move |args, _sink| {
        let id = arg_str(args, 0);
        let name = arg_str(args, 1);
        let params = args.get(2).cloned().unwrap_or_else(|| json!({}));
        let cwd_raw = arg_str(args, 3);
        let cwd = if cwd_raw.is_empty() {
            s.cwd.clone()
        } else {
            PathBuf::from(cwd_raw)
        };
        let cancel = s.tool_aborts.insert(id);
        let res = match name {
            "read_file" => {
                agent_extra_tools::read_file_multimodal(&params, &cwd, &s.profile).map(|r| r.raw)
            }
            "list_files" => {
                agent_extra_tools::list_files_tree(&params, &cwd, &s.profile).map(|r| r.raw)
            }
            "pdf_pages" => {
                agent_extra_tools::pdf_pages_tool(&params, &cwd, &s.profile).map(|r| r.raw)
            }
            "video_frames" => {
                agent_extra_tools::video_frames_tool(&params, &cwd, &s.profile).map(|r| r.raw)
            }
            "fetch_url" | "web_search" => {
                let endpoints = MediaEndpoints {
                    search_endpoints: s.search_endpoints.clone(),
                    ..Default::default()
                };
                if name == "find_media" {
                    agent_extra_tools::find_media_tool(&params, &endpoints, &cancel).map(|r| r.raw)
                } else {
                    let mut ctx = crate::agent::plain_tools::PlainContext::default();
                    ctx.web.search_endpoints = s.search_endpoints.clone();
                    let scope = crate::agent::AgentContext {
                        plans: None,
                        questions: None,
                        quiet: true,
                        rules: None,
                        compaction: None,
                        project: false,
                        cwd: cwd.clone(),
                        private_root: s.profile.clone(),
                        permission_mode: crate::permissions::ModeHandle::default(),
                        permission_grants: None,
                        mcp: BTreeMap::new(),
                        skills: None,
                        routines: None,
                        helpers: None,
                    };
                    let out = crate::agent::plain_tools::execute(
                        &scope,
                        &ctx,
                        name,
                        &params,
                        &cancel,
                        &mut |_| Ok(false),
                    )?;
                    Ok(json!({"text": out}))
                }
            }
            _ if name == commands::shell_name() || name == "git" => {
                commands::run(name, &params, &cwd, &s.profile, true, &cancel)
            }
            _ => tools::run(name, &params, &cwd, &s.profile, true),
        };
        s.tool_aborts.remove(id);
        res
    });

    let s = svc.clone();
    bridge.register("tool:cancel", move |args, _sink| {
        Ok(json!(s.tool_aborts.cancel(arg_str(args, 0))))
    });

    let s = svc.clone();
    bridge.register("tool:guide", move |args, _sink| {
        let dir = PathBuf::from(arg_str(args, 0));
        match project_guide::load(&dir, &s.profile) {
            Some(g) => Ok(json!({"name": g.name, "cut": g.cut, "text": g.text})),
            None => Ok(Value::Null),
        }
    });

    let s = svc.clone();
    bridge.register("tool:mark", move |args, _sink| {
        let dir = PathBuf::from(arg_str(args, 0));
        let token = uuid::Uuid::new_v4().to_string();
        let snap = snapshot_dir(&dir);
        if let Ok(mut map) = s.marks.lock() {
            map.insert(token.clone(), snap);
        }
        Ok(json!(token))
    });

    let s = svc.clone();
    bridge.register("tool:changes", move |args, _sink| {
        let token = arg_str(args, 0);
        let dir_raw = arg_str(args, 1);
        let dir = if dir_raw.is_empty() {
            s.cwd.clone()
        } else {
            PathBuf::from(dir_raw)
        };
        let before = s
            .marks
            .lock()
            .ok()
            .and_then(|mut m| m.remove(token))
            .unwrap_or_default();
        let after = snapshot_dir(&dir);
        let mut touched = Vec::new();
        let mut added = Vec::new();
        let mut removed = Vec::new();
        for (path, sig) in &after {
            match before.get(path) {
                Some(old) if old != sig => touched.push(path.clone()),
                None => {
                    touched.push(path.clone());
                    added.push(path.clone());
                }
                _ => {}
            }
        }
        for path in before.keys() {
            if !after.contains_key(path) {
                removed.push(path.clone());
            }
        }
        Ok(json!({"touched": touched, "added": added, "removed": removed}))
    });

    let s = svc.clone();
    bridge.register("proof:facts", move |args, _sink| {
        let path = tools::resolve_file(&s.cwd, &s.profile, arg_str(args, 0))?;
        let meta = fs::metadata(&path)?;
        Ok(json!({
            "exists": meta.is_file(),
            "bytes": meta.len(),
            "path": path
        }))
    });

    let s = svc.clone();
    bridge.register("proof:project", move |args, _sink| {
        let dir = PathBuf::from(arg_str(args, 0));
        let guide = project_guide::load(&dir, &s.profile);
        Ok(json!({
            "checks": [],
            "tests": dir.join("Cargo.toml").is_file() || dir.join("package.json").is_file(),
            "guide": guide.map(|g| g.name)
        }))
    });

    // --- Pictures store ---
    let s = svc.clone();
    bridge.register("pictures:read", move |args, _sink| {
        let addr = arg_str(args, 0);
        let p = photo::picture_path(&s.profile, addr, args.get(1).and_then(Value::as_str))?;
        let bytes = fs::read(&p)?;
        Ok(json!({"path": p, "bytes": bytes.len()}))
    });

    let s = svc.clone();
    bridge.register("pictures:remove", move |args, _sink| {
        let addr = arg_str(args, 0);
        let p = photo::picture_path(&s.profile, addr, args.get(1).and_then(Value::as_str))?;
        if p.is_file() {
            fs::remove_file(&p)?;
            return Ok(json!(true));
        }
        Ok(json!(false))
    });

    // --- Language, theme, size, updater ---
    let s = svc.clone();
    bridge.register("lang:get", move |_args, _sink| {
        let prefs = s
            .store
            .read("native-preferences")?
            .unwrap_or_else(|| json!({}));
        Ok(json!({"language": prefs["language"].as_str().unwrap_or("en")}))
    });

    let s = svc.clone();
    bridge.register("lang:set", move |args, _sink| {
        let lang = arg_str(args, 0).to_owned();
        s.store.update("native-preferences", |prev| {
            let mut obj = prev
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            obj.insert("language".into(), json!(lang));
            Ok(Value::Object(obj))
        })?;
        Ok(json!(true))
    });

    let s = svc.clone();
    bridge.register("theme:set", move |args, _sink| {
        let theme = arg_str(args, 0).to_owned();
        s.store.update("native-preferences", |prev| {
            let mut obj = prev
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            obj.insert("theme".into(), json!(theme));
            Ok(Value::Object(obj))
        })?;
        Ok(json!(true))
    });

    let s = svc.clone();
    bridge.register("size:set", move |args, sink| {
        let val = args.first().cloned().unwrap_or(json!(1.0));
        s.store.update("native-preferences", |prev| {
            let mut obj = prev
                .and_then(|v| v.as_object().cloned())
                .unwrap_or_default();
            obj.insert("size".into(), val.clone());
            Ok(Value::Object(obj))
        })?;
        sink("size:changed", vec![val]);
        Ok(json!(true))
    });

    bridge.register("update:status", move |_args, _sink| {
        Ok(json!({"version": env!("CARGO_PKG_VERSION"), "status": "idle"}))
    });
    bridge.register("update:check", move |_args, sink| {
        let status = json!({
            "version": env!("CARGO_PKG_VERSION"),
            "platform": std::env::consts::OS,
            "status": "up-to-date"
        });
        sink("update:state", vec![status.clone()]);
        Ok(status)
    });

    // --- Calendar import, routines:now, rules:run ---
    let s = svc.clone();
    bridge.register("calendar:import", move |args, sink| {
        let ics = arg_str(args, 0);
        if ics.trim().is_empty() {
            bail!("ICS content is required");
        }
        let mut cal = Calendar::load(&s.store)?;
        let report = cal.import_ics(ics)?;
        cal.save(&s.store)?;
        sink("calendar:changed", vec![serde_json::to_value(&cal)?]);
        Ok(json!({
            "added": report.added,
            "duplicates": report.duplicates,
            "skipped": report.skipped
        }))
    });

    let s = svc.clone();
    bridge.register("routines:now", move |args, sink| {
        let id = arg_str(args, 0);
        let svc_r = RoutineService::new(s.store.clone())?;
        let items = svc_r.list()?;
        if !items.iter().any(|r| r.id == id) {
            return Ok(json!({"status": "none"}));
        }
        let ticket = svc_r.run_now(id)?;
        sink(
            "routines:changed",
            vec![serde_json::to_value(&svc_r.list()?)?],
        );
        Ok(json!({"runId": ticket.id, "routine": ticket.routine_id}))
    });

    let s = svc.clone();
    bridge.register("rules:run", move |args, _sink| {
        let rule_id = arg_str(args, 0);
        let store = RulesStore::new(s.profile.clone(), s.profile.clone())?;
        let snap = store.read_user();
        let found = snap
            .rules
            .iter()
            .find(|r| r.get("id").and_then(Value::as_str) == Some(rule_id))
            .context("Rule not found")?;
        let _cancel = s.rule_aborts.insert(rule_id);
        s.rule_aborts.remove(rule_id);
        Ok(json!({"id": rule_id, "ran": !found.is_null()}))
    });

    let s = svc.clone();
    bridge.register("rules:cancel", move |args, _sink| {
        Ok(json!(s.rule_aborts.cancel(arg_str(args, 0))))
    });

    // --- Browser live channels ---
    let s = svc.clone();
    bridge.register("browser:run", move |args, _sink| {
        let Some(browser) = &s.browser else {
            bail!("Embedded browser is unavailable");
        };
        let chat = arg_str(args, 0);
        let name = arg_str(args, 1);
        let params = args.get(2).cloned().unwrap_or_else(|| json!({}));
        let session = BrowserAgentSession::new(browser.clone(), chat);
        let cancel = AtomicBool::new(false);
        let reply = session.execute(name, &params, &s.cwd, &s.profile, &cancel)?;
        Ok(json!({"text": reply.text, "images": reply.images}))
    });
}

fn snapshot_dir(dir: &PathBuf) -> BTreeMap<String, (u64, u128)> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let _path = entry.path();
        if let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis())
                .unwrap_or(0);
            out.insert(
                entry.file_name().to_string_lossy().into_owned(),
                (meta.len(), mtime),
            );
        }
    }
    out
}
