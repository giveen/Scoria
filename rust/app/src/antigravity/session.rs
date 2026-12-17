//! Chat-owned ACP sessions. A failed prompt is never replayed into a fresh session.
use super::*;
use crate::providers::CompletionOptions;
use std::sync::Mutex;

#[derive(Clone)]
struct Kept {
    id: String,
    hash: String,
    count: usize,
    system: String,
    generation: String,
    reply: Value,
}
type Slot = Arc<Mutex<Option<Kept>>>;
static CHATS: Mutex<BTreeMap<String, Slot>> = Mutex::new(BTreeMap::new());

pub fn complete(
    config: &ProviderConfig,
    messages: &[Value],
    system: &str,
    options: &CompletionOptions,
    mut delta: impl FnMut(String),
    cancel: &AtomicBool,
) -> Result<Value> {
    // desktop/antigravity.js: side jobs intentionally consume no harness quota.
    if options.copilot_side_job {
        return Ok(
            json!({"content":"","reasoning":"","toolCalls":[],"finishReason":"stop","usage":null}),
        );
    }
    let context = options.antigravity_context.clone().unwrap_or_default();
    let key = if context.temporary { "" } else { &context.key };
    let slot = if key.is_empty() {
        Arc::new(Mutex::new(None))
    } else {
        let mut chats = CHATS
            .lock()
            .map_err(|_| anyhow::anyhow!("Antigravity session state is unavailable"))?;
        if chats.len() >= 256 && !chats.contains_key(key) {
            // Fingerprints persisted on Chat still allow safe resume after eviction.
            if let Some(old) = chats.keys().next().cloned() {
                chats.remove(&old);
            }
        }
        chats.entry(key.into()).or_default().clone()
    };
    let mut kept = loop {
        if cancel.load(Ordering::Acquire) {
            bail!("Request cancelled");
        }
        match slot.try_lock() {
            Ok(guard) => break guard,
            Err(std::sync::TryLockError::WouldBlock) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Err(_) => bail!("Antigravity chat state is unavailable"),
        }
    };
    let mut runtime = Runtime::start(config, cancel)?;
    let mut history = messages.to_vec();
    if !system.is_empty() {
        history.insert(0, json!({"role":"system","content":system}));
    }
    let vision = options.vision.unwrap_or(true);
    let built = helpers::build_prompt(&history, vision);
    let system_hash = helpers::hash_text(&built.system);
    let turns_hash = helpers::hash_turns(&built.turns);
    let saved = kept.clone().or_else(|| {
        let id = context.saved["agySessionId"].as_str()?;
        (!key.is_empty() && !id.is_empty()).then(|| Kept {
            id: id.into(),
            hash: context.saved["agyHash"].as_str().unwrap_or("").into(),
            count: context.saved["agyCount"].as_u64().unwrap_or(0) as usize,
            system: context.saved["agySystemHash"].as_str().unwrap_or("").into(),
            generation: String::new(),
            reply: Value::Null,
        })
    });
    let compatible = saved.as_ref().filter(|state| {
        state.system == system_hash
            && state.count > 0
            && state.count < built.turns.len()
            && helpers::hash_turns(&built.turns[..state.count]) == state.hash
    });
    let cwd = if context.cwd.as_os_str().is_empty() {
        home()
    } else {
        context.cwd.clone()
    };
    let mut params =
        json!({"cwd":cwd,"mcpServers":helpers::mcp_servers(&json!(context.mcp_servers))});
    let directories = helpers::additional_directories(&json!(context.additional_directories));
    if !directories.is_empty() {
        params["additionalDirectories"] = json!(directories);
    }
    let mut current: Option<(String, Value, Vec<Value>)> = None;
    if let Some(saved) = compatible {
        let tail = helpers::tail_blocks(&built.turns[saved.count..], vision, &built.tool_names);
        if saved.generation == runtime.rpc.generation {
            current = Some((saved.id.clone(), saved.reply.clone(), tail));
        } else {
            let mut resume = params.clone();
            resume["sessionId"] = json!(saved.id);
            match runtime.call(
                "session/resume",
                resume,
                Some(Duration::from_secs(15)),
                cancel,
                &mut |_| {},
            ) {
                Ok(reply) => {
                    if let Some(id) = reply["sessionId"].as_str().filter(|id| !id.is_empty()) {
                        current = Some((id.into(), reply, tail));
                    }
                }
                Err(error) if cancel.load(Ordering::Acquire) => return Err(error),
                Err(_) => {} // No prompt has run: a refused resume can safely start fresh.
            }
        }
    }
    if current.is_none() {
        if let Some(old) = kept
            .take()
            .filter(|old| old.generation == runtime.rpc.generation)
        {
            runtime.close(&old.id);
        }
        let append = runtime.agent["_meta"]["antigravity"]["systemPrompt"]["append"] == true
            || runtime.agent["agentCapabilities"]["_meta"]["antigravity"]["systemPrompt"]["append"]
                == true;
        if append && !built.system.is_empty() {
            params["_meta"] = json!({"antigravity":{"systemPrompt":{"append":built.system}}});
        }
        let reply = runtime.call(
            "session/new",
            params,
            Some(Duration::from_secs(30)),
            cancel,
            &mut |_| {},
        )?;
        let id = reply["sessionId"]
            .as_str()
            .filter(|id| !id.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Antigravity CLI returned no session"))?
            .to_owned();
        let mut blocks = built.blocks.clone();
        if !append && !built.system.is_empty() {
            blocks.insert(
                0,
                json!({"type":"text","text":format!("{}\n\n",built.system)}),
            );
        }
        current = Some((id, reply, blocks));
    }
    let (id, reply, blocks) = current.expect("session established");
    let outcome = (|| -> Result<Value> {
        runtime.activate(&id, cancel)?;
        configure(&mut runtime, &id, &reply, config, options, &context, cancel)?;
        let mut content = String::new();
        let mut reasoning = String::new();
        let mut images = Vec::new();
        let mut image_overflow = false;
        let mut files = Vec::new();
        let answer = runtime.call(
            "session/prompt",
            json!({"sessionId":id,"prompt":blocks}),
            None,
            cancel,
            &mut |mut event| {
                match event["type"].as_str().unwrap_or("") {
                    "content" => {
                        if let Some(text) = event["delta"].as_str() {
                            content.push_str(text);
                            delta(text.into());
                        }
                    }
                    "reasoning" => {
                        if let Some(text) = event["delta"].as_str() {
                            reasoning.push_str(text);
                        }
                    }
                    "images" if !image_overflow => {
                        if let Some(list) = event["images"].as_array() {
                            images.extend(list.iter().cloned());
                        }
                    }
                    "activity" => {
                        if !image_overflow {
                            super::images::note(&event["update"], &mut files, &mut images);
                        }
                        event.as_object_mut().map(|map| map.remove("update"));
                    }
                    _ => {}
                }
                if !image_overflow
                    && images
                        .iter()
                        .map(|image| image["url"].as_str().map_or(0, str::len))
                        .sum::<usize>()
                        > super::images::MAX_TOTAL
                {
                    images.clear();
                    image_overflow = true;
                }
                if event["type"] != "images"
                    && let Some(progress) = &options.antigravity_progress
                {
                    (progress.0)(event);
                }
            },
        )?;
        if image_overflow {
            bail!("Antigravity generated images exceed the 256 MiB total size limit");
        }
        super::images::collect(&mut content, &mut images, files, &cwd, &id)?;
        let finish = match answer["stopReason"].as_str() {
            Some("max_tokens") => "length",
            Some("refusal") => "content_filter",
            _ => "stop",
        };
        let mut result = json!({"content":content,"reasoning":reasoning,"toolCalls":[],"finishReason":finish,"usage":null});
        if !images.is_empty() {
            result["images"] = json!(images);
        }
        if runtime.used > 0 {
            result["contextUsed"] = json!(runtime.used);
        }
        if runtime.size > 0 {
            result["contextWindow"] = json!(runtime.size);
        }
        if !key.is_empty() {
            *kept = Some(Kept {
                id: id.clone(),
                hash: turns_hash.clone(),
                count: built.turns.len(),
                system: system_hash.clone(),
                generation: runtime.rpc.generation.clone(),
                reply,
            });
            result["agySessionId"] = json!(id);
            result["agyHash"] = json!(turns_hash);
            result["agyCount"] = json!(built.turns.len());
            result["agySystemHash"] = json!(system_hash);
        }
        Ok(result)
    })();
    if outcome.is_err() || key.is_empty() {
        if outcome.is_err() {
            let _ = runtime
                .rpc
                .notify("session/cancel", json!({"sessionId":id}));
            *kept = None;
        }
        runtime.close(&id);
    }
    outcome
}

fn configure(
    runtime: &mut Runtime,
    id: &str,
    reply: &Value,
    config: &ProviderConfig,
    options: &CompletionOptions,
    context: &SessionContext,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut attempt = |method: &str, params: Value| {
        runtime.call(
            method,
            params,
            Some(Duration::from_secs(5)),
            cancel,
            &mut |_| {},
        )
    };
    let model = config
        .model
        .strip_prefix("antigravity:")
        .unwrap_or(&config.model);
    if helpers::offered_models(reply, 0.)
        .iter()
        .any(|entry| entry["api"] == model)
        && attempt("session/set_model", json!({"sessionId":id,"modelId":model})).is_err()
    {
        let _ = attempt(
            "session/set_config_option",
            json!({"sessionId":id,"configId":"model","value":model}),
        );
    }
    let configs = reply["configOptions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if let Some(level) = helpers::thinking(options.effort.as_deref().unwrap_or(""))
        .or_else(|| helpers::thinking(options.thinking.as_deref().unwrap_or("")))
        && let Some(option) = configs.iter().find(|o| {
            format!(
                "{} {}",
                o["id"].as_str().unwrap_or(""),
                o["name"].as_str().unwrap_or("")
            )
            .to_ascii_lowercase()
            .contains("think")
                || format!("{} {}", o["id"], o["name"])
                    .to_ascii_lowercase()
                    .contains("effort")
        })
        && let Some(value) = option["options"].as_array().and_then(|values| {
            values
                .iter()
                .find(|v| {
                    v["value"]
                        .as_str()
                        .is_some_and(|v| v.eq_ignore_ascii_case(level))
                })
                .or_else(|| {
                    values.iter().find(|v| {
                        v["name"]
                            .as_str()
                            .is_some_and(|v| v.eq_ignore_ascii_case(level))
                    })
                })
        })
    {
        let _ = attempt(
            "session/set_config_option",
            json!({"sessionId":id,"configId":option["id"],"value":value["value"]}),
        );
    }
    if let Some(mode) = helpers::mode(&context.mode) {
        let option = configs.iter().find(|o| {
            format!(
                "{} {}",
                o["id"].as_str().unwrap_or(""),
                o["name"].as_str().unwrap_or("")
            )
            .to_ascii_lowercase()
            .contains("mode")
        });
        if let Some(option) = option
            && option["options"]
                .as_array()
                .is_some_and(|values| values.iter().any(|v| v["value"] == mode))
        {
            let _ = attempt(
                "session/set_config_option",
                json!({"sessionId":id,"configId":option["id"],"value":mode}),
            );
        } else {
            let _ = attempt("session/set_mode", json!({"sessionId":id,"modeId":mode}));
        }
    }
    if cancel.load(Ordering::Acquire) {
        bail!("Request cancelled");
    }
    Ok(())
}
