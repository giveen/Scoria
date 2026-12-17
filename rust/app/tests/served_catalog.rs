use scoria::{provider_catalog::CatalogueError, providers::ProviderConfig, served_catalog};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let path = std::env::temp_dir().join(format!(
        "scoria-served-catalog-{}.json",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&path, serde_json::to_vec(cases).unwrap()).unwrap();
    let out = Command::new("node")
        .arg("tests/support/served_catalog.cjs")
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn original_address_thinking_descriptions_and_errors() {
    let mut cases = Vec::new();
    for provider in ["local", "custom"] {
        for address in [
            " localhost:1234/v1/ ",
            "127.0.0.1:9876",
            "not-a-url",
            "example.invalid/api",
            "https://example.invalid/v2beta1/messages",
            "http://[::1]:1234/v1",
            "https://owned.invalid/path/v1alpha2",
        ] {
            cases.push(json!({"kind":"place","provider":provider,"address":address,"key":" owned-fixture "}));
        }
    }
    for values in [
        json!([]),
        json!([false]),
        json!([true]),
        json!([false, true]),
        json!(["off", "high", "low", "extra", "low"]),
        json!(["auto", "none"]),
    ] {
        for standard in [json!(null), json!(false), json!("high")] {
            cases.push(json!({"kind":"chosen","values":values,"standard":standard}));
        }
    }
    for model in [
        json!({}),
        json!({"context_length":0,"context_window":128000}),
        json!({"context_length":null,"context_window":"131072"}),
        json!({"meta":{"n_ctx":65536}}),
    ] {
        cases.push(json!({"kind":"window","model":model}));
    }
    for provider in ["local", "custom"] {
        for id in ["owned", "Qwen4-35B-A3B", "qwen3.6-35b", "not-qwen"] {
            for vision in [json!(null), json!(true), json!(false)] {
                cases.push(json!({"kind":"describe","provider":provider,"model":{"id":id,"context":128000,"vision":vision,"tools":false}}));
            }
        }
    }
    for (status, body) in [
        (
            500,
            json!({"error":{"message":"will not fit","type":"memory_error"}}),
        ),
        (
            0,
            json!({"error":{"code":"429","message":"busy"},"type":"rate_limit_error"}),
        ),
        (0, json!({"status_code":402,"error":"no credit"})),
        (
            503,
            json!({"error":{"status":401,"type":"overloaded_error"}}),
        ),
        (0, json!(null)),
    ] {
        cases.push(json!({"kind":"problem","status":status,"body":body}));
    }
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let actual = match case["kind"].as_str().unwrap() {
            "place" => {
                let p = served_catalog::place(
                    case["provider"].as_str().unwrap(),
                    case["address"].as_str().unwrap(),
                    case["key"].as_str().unwrap(),
                )
                .unwrap();
                json!({"id":p.id,"bases":p.bases,"root":p.root,"token":if case["provider"]=="custom"{"owned-fixture"}else{""}})
            }
            "chosen" => served_catalog::chosen(&case["values"], &case["standard"]),
            "window" => json!(served_catalog::window_of(&case["model"])),
            "describe" => {
                served_catalog::described(case["provider"].as_str().unwrap(), &case["model"])
            }
            "problem" => {
                let error =
                    served_catalog::problem(&case["body"], case["status"].as_u64().unwrap() as u16);
                json!({"status":error.status,"code":error.code,"message":error.message})
            }
            _ => unreachable!(),
        };
        assert_eq!(actual, want, "{case}");
    }
    for address in [
        "http://user:secret@owned.invalid",
        "file:///tmp/owned",
        "https://owned.invalid/path?key=secret",
    ] {
        assert!(served_catalog::place("custom", address, "").is_err());
    }
}
struct Peer {
    base: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    seen: Arc<Mutex<Vec<Value>>>,
}
impl Peer {
    fn new(routes: Value) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let observed = seen.clone();
        let thread = std::thread::spawn(move || {
            let routes = Arc::new(routes);
            let mut workers = Vec::new();
            while !done.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let routes = routes.clone();
                        let seen = observed.clone();
                        workers.push(std::thread::spawn(move||{stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();let mut bytes=Vec::new();let mut chunk=[0;4096];let end=loop{let n=stream.read(&mut chunk).unwrap();if n==0{return;}bytes.extend_from_slice(&chunk[..n]);if let Some(end)=bytes.windows(4).position(|w|w==b"\r\n\r\n"){break end+4;}};let header=String::from_utf8(bytes[..end].to_vec()).unwrap();let length=header.lines().find_map(|line|line.to_ascii_lowercase().strip_prefix("content-length:").map(|value|value.trim().parse::<usize>().unwrap())).unwrap_or(0);while bytes.len()-end<length{let n=stream.read(&mut chunk).unwrap();if n==0{return;}bytes.extend_from_slice(&chunk[..n]);}let path=header.split_whitespace().nth(1).unwrap();let body=if length>0{serde_json::from_slice(&bytes[end..end+length]).unwrap()}else{Value::Null};seen.lock().unwrap().push(json!({"path":path,"body":body,"auth":header.lines().find(|line|line.to_ascii_lowercase().starts_with("authorization:")).unwrap_or("")}));let key=body["model"].as_str().map(|id|format!("{path}#{id}"));let reply=key.as_ref().and_then(|key|routes.get(key)).or_else(||routes.get(path)).cloned().unwrap_or(json!({"status":404,"body":{"error":{"message":"owned missing endpoint"}}}));let payload=serde_json::to_vec(&reply["body"]).unwrap();write!(stream,"HTTP/1.1 {} Owned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",reply["status"],payload.len()).unwrap();let _=stream.write_all(&payload);}));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2))
                    }
                    Err(error) => panic!("{error}"),
                }
            }
            for worker in workers {
                worker.join().unwrap();
            }
        });
        Self {
            base: format!("http://{address}"),
            stop,
            thread: Some(thread),
            seen,
        }
    }
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.thread.take().unwrap().join().unwrap();
    }
}
fn reply(body: Value) -> Value {
    json!({"status":200,"body":body})
}
#[test]
fn owned_detection_matches_actual_ollama_lmstudio_llamacpp_and_custom_models() {
    let mut fixtures = Vec::new();
    let mut routes = BTreeMap::new();
    routes.insert(
        "/api/tags",
        reply(json!({"models":[{"name":"owned-vision"},{"name":"embed-owned"}]})),
    );
    routes.insert(
        "/api/ps",
        reply(json!({"models":[{"name":"owned-vision","context_length":32768}]})),
    );
    routes.insert("/api/show#owned-vision",reply(json!({"model_info":{"owned.context_length":262144},"capabilities":["completion","vision","tools"],"thinking":{"values":[false,"low","high"],"default":"high"}})));
    routes.insert(
        "/api/show#embed-owned",
        reply(json!({"capabilities":["embedding"]})),
    );
    fixtures.push(json!({"provider":"local","routes":routes}));
    fixtures.push(json!({"provider":"local","routes":{"/api/v1/models":reply(json!({"models":[{"key":"owned","type":"llm","max_context_length":256000,"loaded_instances":[{"id":"loaded-alias","config":{"context_length":128000}}],"capabilities":{"vision":true,"reasoning":{"allowed_options":["off","low","high"],"default":"high"}}}]})),"/v1/models":reply(json!({"data":[{"id":"loaded-alias"}]}))}}));
    fixtures.push(json!({"provider":"local","routes":{"/api/v0/models":reply(json!({"data":[{"id":"owned-old","type":"vlm","max_context_length":200000}]})),"/v1/models":reply(json!({"data":[{"id":"owned-old"},{"id":"whisper-skip"}]}))}}));
    fixtures.push(json!({"provider":"local","routes":{"/props":reply(json!({"default_generation_settings":{"n_ctx":65536},"modalities":{"vision":false},"chat_template_caps":{"supports_reasoning_effort":true}})),"/v1/models":reply(json!({"data":[{"id":"owned-llama","meta":{"n_ctx_train":128000}}]}))}}));
    fixtures.push(json!({"provider":"custom","key":"owned-key","routes":{"/service/models":{"status":404,"body":{}},"/service/v1/models":reply(json!({"data":[{"id":"owned-custom","context_window":200000,"architecture":{"input_modalities":["text","image"]}},{"id":"rerank-skip"}]}))}}));
    let expected = oracle(&fixtures);
    for (case, want) in fixtures.iter().zip(expected) {
        let peer = Peer::new(case["routes"].clone());
        let provider = case["provider"].as_str().unwrap();
        let config = ProviderConfig {
            id: provider.into(),
            base_url: format!(
                "{}{}",
                peer.base,
                if provider == "custom" {
                    "/service"
                } else {
                    "/v1"
                }
            ),
            api_key: if provider == "custom" {
                "owned-key".into()
            } else {
                "poison-must-not-be-sent".into()
            },
            ..Default::default()
        };
        let models = served_catalog::models(&config, &AtomicBool::new(false)).unwrap();
        assert_eq!(json!({"models":models}), want, "{case}");
        let seen = peer.seen.lock().unwrap();
        assert!(seen.iter().all(|request| if provider == "local" {
            request["auth"] == ""
        } else {
            request["auth"].as_str().unwrap().contains("owned-key")
        }));
    }
}
#[test]
fn custom_auth_rejection_never_falls_back_to_another_base() {
    let peer = Peer::new(
        json!({"/service/models":{"status":401,"body":{"error":{"message":"owned key required"}}}}),
    );
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: format!("{}/service", peer.base),
        ..Default::default()
    };
    let error = served_catalog::models(&config, &AtomicBool::new(false)).unwrap_err();
    assert_eq!(CatalogueError::from_error(&error).status, 401);
    assert_eq!(peer.seen.lock().unwrap().len(), 1);
}
#[test]
fn catalogue_views_share_actual_source_refusal_semantics_and_server_scope() {
    let mut cases = Vec::new();
    for provider in ["local", "custom"] {
        for id in ["owned", "Qwen4-35B-A3B"] {
            for bits in 0..16 {
                cases.push(json!({"kind":"describe","provider":provider,"model":{"id":id,"context":131072,"vision":true,"tools":true,"think":{"efforts":["none","low"],"defaultEffort":"low","thinking":"levels"}},"refused":{"tools":bits&1!=0,"pictures":bits&2!=0,"thinking":bits&4!=0,"quiet":bits&8!=0}}));
            }
        }
    }
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let server = format!("owned-refusal-{}", uuid::Uuid::new_v4());
        let id = case["model"]["id"].as_str().unwrap();
        let mut flags = scoria::served_inference::refused(&server, id);
        flags.tools = case["refused"]["tools"] == true;
        flags.pictures = case["refused"]["pictures"] == true;
        flags.thinking = case["refused"]["thinking"] == true;
        flags.quiet = case["refused"]["quiet"] == true;
        scoria::served_inference::record_refusal(&server, id, flags);
        assert_eq!(
            served_catalog::described_at(
                case["provider"].as_str().unwrap(),
                &server,
                &case["model"]
            ),
            want,
            "{case}"
        );
        assert_eq!(
            served_catalog::described_at(
                case["provider"].as_str().unwrap(),
                "independent-owned-server",
                &case["model"]
            ),
            served_catalog::described(case["provider"].as_str().unwrap(), &case["model"])
        );
    }
}
