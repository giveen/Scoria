use scoria::{provider_catalog, providers::ProviderConfig};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let path = std::env::temp_dir().join(format!(
        "scoria-provider-catalog-{}.json",
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&path, serde_json::to_vec(cases).unwrap()).unwrap();
    let out = Command::new("node")
        .arg("tests/support/provider_catalog.cjs")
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
fn model_capabilities_companies_prices_and_thinking_match_actual_source() {
    let mut cases = vec![
        json!({"provider":"deepseek","body":{"data":[{"id":"owned","name":"Owned","context_window":128000,"max_output_tokens":8192,"effort":{"supported_levels":["high","extra"],"default_level":"high"},"input_modalities":["text"]},{"id":"unnamed"},{"name":"missing identifier"}]}}),
    ];
    for levels in [
        json!(null),
        json!([]),
        json!([false]),
        json!(["low","extra",{"id":"high"}]),
        json!([{"name":"max"}]),
    ] {
        cases.push(json!({"provider":"deepseek","body":{"data":[{"id":"levels","context_window":"131072","efforts":levels}]}}));
    }
    let raw = json!([{"id":"company/one","name":"Company: One","context_length":128000,"architecture":{"input_modalities":["text","image"],"output_modalities":["text"]},"supported_parameters":["tools","reasoning"],"reasoning":{"supported_efforts":["high","low","extra"],"default_effort":"high"},"pricing":{"prompt":"0.000002","completion":"0.000004","overrides":[{"min_prompt_tokens":200000,"prompt":"0.000004","completion":"0.000006"}]}},{"id":"company/two","name":"Two","top_provider":{"context_length":256000,"max_completion_tokens":16000},"supported_parameters":[]},{"id":"other-author/three","architecture":{"modality":"text->text"}},{"id":"image/painter","architecture":{"modality":"text->image"}},{"id":"router/auto","architecture":{"input_modalities":["text"],"output_modalities":["text","image"],"tokenizer":"Router"}}]);
    cases.push(json!({"provider":"openrouter","body":{"data":raw}}));
    for reasoning in [
        json!(null),
        json!({}),
        json!({"mandatory":true,"supported_efforts":["max"]}),
        json!({"default_enabled":false,"supported_efforts":["high","medium"]}),
        json!({"supported_efforts":["none","xhigh","max"],"default_effort":"xhigh"}),
    ] {
        for pricing in [
            json!(null),
            json!({"prompt":null,"completion":-1}),
            json!({"prompt":"bad","overrides":[]}),
            json!({"prompt":"2","overrides":[{"min_prompt_tokens":"100000","prompt":"4"},{"min_prompt_tokens":"100000","prompt":"5"},{"min_prompt_tokens":65536,"prompt":"bad"}]}),
        ] {
            cases.push(json!({"provider":"openrouter","body":{"data":[{"id":"think/one","name":"Think: One","reasoning":reasoning,"supported_parameters":["reasoning"],"pricing":pricing}]}}));
        }
    }
    for (case, want) in cases.iter().zip(oracle(&cases)) {
        let actual = if case["provider"] == "deepseek" {
            provider_catalog::deepseek_models(&case["body"])
        } else {
            provider_catalog::openrouter_models(&case["body"]).unwrap()
        };
        assert_eq!(json!(actual), want, "{case}");
    }
}
fn owned(
    provider: &str,
    body: Value,
    status: u16,
) -> (ProviderConfig, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut chunk = [0; 4096];
        while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut chunk).unwrap();
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
        }
        let body = serde_json::to_vec(&body).unwrap();
        write!(stream,"HTTP/1.1 {status} Owned\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).unwrap();
        stream.write_all(&body).unwrap();
        String::from_utf8(bytes).unwrap()
    });
    (
        ProviderConfig {
            id: provider.into(),
            name: provider.into(),
            base_url: format!("http://{address}/v1"),
            api_key: "owned-card-fixture".into(),
            kind: "openai".into(),
            ..Default::default()
        },
        thread,
    )
}
#[test]
fn source_endpoint_identity_and_typed_rejections_use_only_owned_http() {
    for provider in ["deepseek", "openrouter"] {
        let (config, thread) = owned(
            provider,
            json!({"data":[{"id":"company/model","name":"Company: Model","context_length":128000}]}),
            200,
        );
        let rows = provider_catalog::models(&config, &[], &AtomicBool::new(false)).unwrap();
        assert_eq!(rows.len(), 1);
        let request = thread.join().unwrap().to_ascii_lowercase();
        assert!(request.starts_with(if provider == "openrouter" {
            "get /v1/models/user "
        } else {
            "get /v1/models "
        }));
        assert!(request.contains("authorization: bearer owned-card-fixture"));
        if provider == "openrouter" {
            assert!(request.contains("http-referer: https://github.com/giveen/scoria"));
            assert!(request.contains("x-title: scoria"));
        }
    }
    let (config, thread) = owned(
        "openrouter",
        json!({"error":{"message":"Provider returned error","type":"billing_error","metadata":{"raw":"Owned provider detail"}}}),
        429,
    );
    let error = provider_catalog::models(&config, &[], &AtomicBool::new(false)).unwrap_err();
    let problem = provider_catalog::CatalogueError::from_error(&error);
    assert_eq!(
        (
            problem.status,
            problem.code.as_str(),
            problem.message.as_str()
        ),
        (429, "billing_error", "Owned provider detail")
    );
    thread.join().unwrap();
}
#[test]
fn cancelled_catalogue_drops_stalled_owned_headers_without_replay() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let signal = cancel.clone();
    let peer = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut header = [0; 2048];
        assert!(stream.read(&mut header).unwrap() > 0);
        signal.store(true, Ordering::Release);
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut byte = [0; 1];
        assert_eq!(stream.read(&mut byte).unwrap(), 0);
    });
    let config = ProviderConfig {
        id: "openrouter".into(),
        base_url: format!("http://{address}"),
        api_key: "owned".into(),
        ..Default::default()
    };
    let started = Instant::now();
    assert!(provider_catalog::models(&config, &[], &cancel).is_err());
    assert!(started.elapsed() < Duration::from_secs(2));
    peer.join().unwrap();
}
