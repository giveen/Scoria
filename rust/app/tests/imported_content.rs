use scoria::{
    providers::{self, CompletionOptions, ProviderConfig},
    store::Store,
    user_context::UserContext,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    sync::atomic::AtomicBool,
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-imported-content-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .into()
}
fn generic_request(messages: &[Value]) -> Value {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let job = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(2)))
            .unwrap();
        let mut reader = BufReader::new(socket.try_clone().unwrap());
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse::<usize>().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        let reply=json!({"choices":[{"message":{"content":"Owned history accepted"},"finish_reason":"stop"}]}).to_string();
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).unwrap();
        serde_json::from_slice::<Value>(&body).unwrap()
    });
    providers::complete(
        &ProviderConfig {
            id: "custom".into(),
            base_url: url,
            model: "owned-model".into(),
            ..Default::default()
        },
        messages,
        "",
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    job.join().unwrap()
}
fn native_message() -> Value {
    json!({"role":"user","text":"Inspect cached native files","content":"Inspect cached native files","nativeAttachmentAgent":true,"attachments":[{"name":"native.png","image":true,"payload":{"type":"image","url":"data:image/png;base64,Y2FjaGVk","path":"/not-present/native.png"}},{"name":"native.txt","payload":{"type":"text","text":"Cached native file contents","path":"/not-present/native.txt"}}]})
}
fn context(fixture: &Fixture) -> scoria::user_context::Snapshot {
    let store = Store::new(fixture.0.join("store"));
    store.write("context",&json!({"version":1,"instructions":"","files":[{"id":"settings-picture","name":"settings.png","kind":"image"}]})).unwrap();
    store
        .write(
            "context/settings-picture",
            &json!({"url":"data:image/png;base64,c2V0dGluZ3M="}),
        )
        .unwrap();
    UserContext::new(store).snapshot().unwrap()
}

#[test]
fn actual_original_slim_text_image_pdf_video_and_pasted_payloads_survive_imported_requests() {
    let fixture = Fixture::new();
    let missing = fixture.0.join("removed");
    let cases = json!([
        {"text":"Read this text","agent":false,"attachments":[{"name":"notes.txt","size":100,"payload":{"type":"text","text":"Cached Ω contents after removal","path":missing.join("notes.txt")}}]},
        {"text":"Read this picture","agent":false,"attachments":[{"name":"photo.png","size":40,"image":true,"width":2,"height":2,"note":"Cached note","payload":{"type":"image","url":"data:image/png;base64,Y2FjaGVk"}}]},
        {"text":"What changed?","agent":true,"attachments":[{"name":"Pasted log","size":1000,"pasted":{"preview":"first line","lines":4},"payload":{"type":"text","text":"first line\nsecond line\nthird line\nlast line"}}]},
        {"text":"Read the scan","agent":true,"attachments":[{"name":"scan.pdf","size":2000,"payload":{"type":"none","pdf":true,"path":missing.join("scan.pdf"),"pages":2,"pictures":[{"page":1,"url":"data:image/png;base64,c2Nhbg=="}]}}]},
        {"text":"Watch the old clip","agent":true,"attachments":[{"name":"clip.mp4","size":3000,"payload":{"type":"video","path":missing.join("clip.mp4"),"duration":3.1,"width":640,"height":480,"poster":"data:image/png;base64,cG9zdGVy"}}]},
        {"text":"Keep both","agent":false,"attachments":[{"name":"first.png","size":20,"image":true,"payload":{"type":"image","url":"data:image/png;base64,Zmlyc3Q="}},{"name":"report.txt","size":40,"note":"original & exact","payload":{"type":"text","text":"Mixed cached file text"}}]},
        {"text":"Keep the file context","agent":true,"attachments":[{"name":"data.bin","size":4000,"payload":{"type":"none","path":missing.join("data.bin")}}]}
    ]);
    let input = fixture.0.join("cases.json");
    fs::write(&input, cases.to_string()).unwrap();
    let output = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/imported_content.cjs"
        ))
        .arg(root())
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    for (index, case) in original.iter().enumerate() {
        let entry = case["entry"].clone();
        let before = serde_json::to_vec(&entry).unwrap();
        let messages = vec![entry.clone()];
        let response = scoria::responses::convert_messages(&messages, "", true).unwrap();
        assert_eq!(response, case["openai"], "Responses case{index}");
        let anthropic = scoria::anthropic::convert_messages(&messages, "", true, false).unwrap();
        assert_eq!(anthropic, case["anthropic"], "Anthropic case{index}");
        let body = generic_request(&messages);
        assert_eq!(
            body["messages"], case["wire"],
            "ChatCompletions case{index}"
        );
        assert_eq!(serde_json::to_vec(&entry).unwrap(), before);
        assert!(!missing.exists());
        // Even a richer old card must not replace already serialized content.
        let mut rich = entry.clone();
        rich["attachments"] = cases[index]["attachments"].clone();
        assert_eq!(
            scoria::responses::convert_messages(&[rich.clone()], "", true).unwrap(),
            case["openai"]
        );
        assert_eq!(generic_request(&[rich]), body);
    }
}

#[test]
fn native_payloads_materialize_once_and_settings_prefix_and_original_records_are_preserved() {
    let fixture = Fixture::new();
    let message = native_message();
    let before = serde_json::to_vec(&message).unwrap();
    let files: Vec<scoria::attachments::Attachment> =
        serde_json::from_value(message["attachments"].clone()).unwrap();
    let expected =
        scoria::attachments::openai_content(message["text"].as_str().unwrap(), &files, true);
    let raw = generic_request(std::slice::from_ref(&message));
    assert_eq!(raw["messages"][0]["content"], expected);
    let prepared = raw["messages"].as_array().unwrap().clone();
    assert_eq!(generic_request(&prepared), raw);
    let snapshot = context(&fixture);
    let decorated = snapshot.with_pictures(std::slice::from_ref(&message));
    let parts = decorated[0]["content"].as_array().unwrap();
    assert_eq!(
        parts[1]["image_url"]["url"],
        "data:image/png;base64,c2V0dGluZ3M="
    );
    assert_eq!(
        parts[3]["image_url"]["url"],
        "data:image/png;base64,Y2FjaGVk"
    );
    assert_eq!(
        parts
            .iter()
            .filter(|part| part["type"] == "image_url")
            .count(),
        2
    );
    assert_eq!(
        generic_request(&decorated)["messages"][0]["content"],
        decorated[0]["content"]
    );
    let once = scoria::responses::convert_messages(&decorated, "", true).unwrap();
    let twice =
        scoria::responses::convert_messages(raw["messages"].as_array().unwrap(), "", true).unwrap();
    assert_eq!(
        twice,
        scoria::responses::convert_messages(std::slice::from_ref(&message), "", true).unwrap()
    );
    assert_eq!(
        once["input"][0]["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|part| part["type"] == "input_image")
            .count(),
        2
    );
    assert_eq!(serde_json::to_vec(&message).unwrap(), before);
}

#[test]
fn malformed_native_payloads_are_still_rejected_after_context_decoration() {
    let fixture = Fixture::new();
    let mut message = native_message();
    message["attachments"][0]["payload"]["type"] = json!(4);
    let messages = context(&fixture).with_pictures(&[message]);
    assert!(
        scoria::responses::convert_messages(&messages, "", true)
            .unwrap_err()
            .to_string()
            .contains("Invalid saved attachments")
    );
    assert!(scoria::anthropic::convert_messages(&messages, "", true, false).is_err());
    let error = providers::complete(
        &ProviderConfig {
            id: "copilot".into(),
            base_url: "/not-a-real-cli".into(),
            model: "owned".into(),
            ..Default::default()
        },
        &messages,
        "",
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap_err();
    assert!(error.to_string().contains("Invalid saved attachments"));
    let aside = providers::complete_with_options(
        &ProviderConfig {
            id: "antigravity".into(),
            base_url: "/not-a-real-cli".into(),
            ..Default::default()
        },
        &messages,
        "",
        &CompletionOptions {
            copilot_side_job: true,
            ..Default::default()
        },
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(aside["content"], "");
}

#[test]
fn multiple_native_pdfs_keep_the_original_sixteen_page_request_budget() {
    let pdf = |name: &str| json!({"name":name,"payload":{"type":"none","pdf":true,"pages":12,"pictures":(1..=12).map(|page|json!({"page":page,"url":format!("data:image/png;base64,{name}-{page}")})).collect::<Vec<_>>()}});
    let message = json!({"role":"user","text":"Two PDFs","content":"Two PDFs","attachments":[pdf("first.pdf"),pdf("second.pdf")]});
    let content = generic_request(&[message])["messages"][0]["content"].clone();
    let parts = content.as_array().unwrap();
    assert_eq!(
        parts
            .iter()
            .filter(|part| part["type"] == "image_url")
            .count(),
        16
    );
    assert!(
        parts
            .iter()
            .any(|part| part["image_url"]["url"] == "data:image/png;base64,second.pdf-4")
    );
    assert!(
        !parts
            .iter()
            .any(|part| part["image_url"]["url"] == "data:image/png;base64,second.pdf-5")
    );
}

#[cfg(unix)]
#[test]
fn both_owned_cli_boundaries_receive_native_cached_images_and_file_text() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let message = native_message();
    let before = message.to_string();
    for id in ["copilot", "antigravity"] {
        let cli = fixture.0.join(id);
        let source = if id == "copilot" {
            include_str!("support/copilot_fixture.py")
        } else {
            include_str!("support/antigravity_fixture.py")
        };
        fs::write(&cli, source).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(cli.with_extension("config.json"), "{}").unwrap();
        let options = CompletionOptions {
            copilot_session: (id == "copilot").then(scoria::copilot::Turn::new),
            antigravity_context: Some(scoria::antigravity::SessionContext {
                cwd: fixture.0.clone(),
                temporary: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let result = providers::complete_with_options(
            &ProviderConfig {
                id: id.into(),
                base_url: cli.to_string_lossy().into_owned(),
                model: if id == "copilot" {
                    "gpt-fixture"
                } else {
                    "fixture-model"
                }
                .into(),
                ..Default::default()
            },
            std::slice::from_ref(&message),
            "",
            &options,
            |_| {},
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(result["content"].as_str().is_some_and(|s| !s.is_empty()));
        if id == "antigravity" {
            scoria::antigravity::stop();
        }
        let records = fs::read_to_string(if id == "antigravity" {
            fixture.0.join("agy.log.jsonl")
        } else {
            cli.with_extension("log.jsonl")
        })
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
        let method = if id == "copilot" {
            "session.send"
        } else {
            "session/prompt"
        };
        let prompt = &records.iter().find(|row| row["method"] == method).unwrap()["params"];
        assert!(prompt.to_string().contains("Cached native file contents"));
        if id == "copilot" {
            assert_eq!(prompt["attachments"].as_array().unwrap().len(), 1);
            assert_eq!(prompt["attachments"][0]["data"], "Y2FjaGVk");
        } else {
            assert_eq!(
                prompt["prompt"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|part| part["type"] == "image")
                    .count(),
                1
            );
        }
    }
    assert_eq!(message.to_string(), before);
}
