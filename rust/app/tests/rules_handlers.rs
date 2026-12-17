use scoria::{
    commands::Commands,
    rules::handlers::{Handlers, Options, fill, launcher, timeout},
};
use serde_json::{Value, json};
#[cfg(target_os = "linux")]
use std::time::Instant;
use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-rules-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn handlers(&self) -> Handlers {
        Handlers::with_environment(
            self.0.clone(),
            self.0.join("private"),
            BTreeMap::from([
                ("PATH".into(), "/bin:/usr/bin".into()),
                ("HOME".into(), self.0.to_string_lossy().into_owned()),
                ("VISIBLE".into(), "ambient".into()),
                ("ELECTRON_BAD".into(), "removed".into()),
                ("npm_bad".into(), "removed".into()),
            ]),
            Commands::default(),
        )
        .unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
#[cfg(unix)]
fn command(mode: &str, extra: &[String]) -> Value {
    let mut args = vec![
        root()
            .join("rust/app/tests/support/rules-child.cjs")
            .to_string_lossy()
            .into_owned(),
        mode.into(),
    ];
    args.extend_from_slice(extra);
    let node = std::process::Command::new("node")
        .args(["-p", "process.execPath"])
        .output()
        .unwrap();
    json!({"type":"command","command":String::from_utf8(node.stdout).unwrap().trim(),"args":args,"timeout":1})
}
fn options() -> Options {
    Options {
        approved: true,
        ..Options::default()
    }
}
#[test]
fn launcher_interpolation_and_timeout_match_actual_source_on_both_platforms() {
    let handlers = json!([{"command":"echo ${X}"},{"command":false},{"command":7,"args":[null,false,{},[1,2]]},{"command":"x","shell":"bash","timeout":0},{"command":"x","shell":"powershell","timeout":"1.5"},{"command":"x","timeout":"Infinity"},{"command":"x","timeout":"-Infinity"},{"command":"x","timeout":[]},{"command":"x","timeout":"0x20"}]);
    let fills = json!([
        "$X ${X} ${MISSING}",
        "${X}${X}",
        "${1NO} ${é} ${X",
        "${UNDER_1}",
        "😀${X}"
    ]);
    for windows in [false, true] {
        for available in [false, true] {
            let temp = Temp::new();
            let env = BTreeMap::from([
                ("X".into(), "value".into()),
                ("UNDER_1".into(), "ok".into()),
                ("ProgramFiles".into(), "C:\\Apps".into()),
            ]);
            let exists = if available {
                vec![
                    "/bin/bash",
                    "C:\\Apps\\Git\\bin\\bash.exe",
                    "C:\\Apps\\PowerShell\\7\\pwsh.exe",
                ]
            } else {
                vec![]
            };
            let request = json!({"mode":"helpers","platform":if windows{"win32"}else{"linux"},"env":env,"exists":exists,"handlers":handlers,"fills":fills});
            let output = std::process::Command::new("node")
                .arg(root().join("rust/app/tests/support/rules-backend.cjs"))
                .arg(root())
                .arg(&temp.0)
                .arg(request.to_string())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
            let got = json!({"launchers":handlers.as_array().unwrap().iter().map(|h|{let launch=launcher(h,windows,&env,|p|exists.contains(&p));json!({"exe":launch.executable,"args":launch.args})}).collect::<Vec<_>>(),"fills":fills.as_array().unwrap().iter().map(|s|fill(s.as_str().unwrap(),&env,false)).collect::<Vec<_>>(),"timeouts":handlers.as_array().unwrap().iter().map(timeout).collect::<Vec<_>>()});
            assert_eq!(got["launchers"], expected["launchers"]);
            assert_eq!(got["fills"], expected["fills"]);
            for (a, b) in got["timeouts"]
                .as_array()
                .unwrap()
                .iter()
                .zip(expected["timeouts"].as_array().unwrap())
            {
                assert_eq!(a.as_f64(), b.as_f64());
            }
        }
    }
}
#[cfg(unix)]
#[tokio::test]
async fn command_stdin_argv_environment_cwd_and_separate_raw_caps() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    let cancel = AtomicBool::new(false);
    let input = json!({"float":2.0,"moment":"BeforeToolUse","unicode":"é😀"});
    let mut opts = options();
    opts.cwd = Some(temp.0.join("missing"));
    opts.env.insert("EXTRA".into(), "own".into());
    let out = handlers
        .run(
            "inspect",
            &command("inspect", &["${EXTRA}".into(), "$EXTRA".into()]),
            &input,
            opts,
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(out["code"], 0);
    let data: Value = serde_json::from_str(out["stdout"].as_str().unwrap()).unwrap();
    assert_eq!(
        data["input"],
        "{\"float\":2,\"moment\":\"BeforeToolUse\",\"unicode\":\"é😀\"}"
    );
    assert_eq!(data["cwd"], temp.0.to_string_lossy().as_ref());
    assert_eq!(data["args"], json!(["own", "$EXTRA"]));
    assert!(data["env"].get("ELECTRON_BAD").is_none());
    assert!(data["env"].get("npm_bad").is_none());
    assert_eq!(
        data["env"]["CLAUDE_PROJECT_DIR"],
        temp.0.join("missing").to_string_lossy().as_ref()
    );
    let out = handlers
        .run(
            "streams",
            &command("streams", &[]),
            &json!({}),
            options(),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(out["code"], 2);
    let stdout = out["stdout"].as_str().unwrap();
    assert!(stdout.starts_with("\u{1b}[31mraw\u{1b}[0m\r\n😀"));
    assert_eq!(stdout.encode_utf16().count(), 65536);
    assert_eq!(out["stderr"].as_str().unwrap().len(), 65536);
}
#[cfg(unix)]
#[tokio::test]
async fn approval_private_and_pre_cancel_guards_precede_effects() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    let cancel = AtomicBool::new(false);
    let marker = temp.0.join("effect");
    let h = json!({"type":"command","command":format!("touch {}",marker.display())});
    assert!(
        handlers
            .run("unapproved", &h, &json!({}), Options::default(), &cancel)
            .await
            .is_err()
    );
    fs::create_dir_all(temp.0.join("private/project")).unwrap();
    let mut opts = options();
    opts.cwd = Some(temp.0.join("private/project"));
    assert!(
        handlers
            .run("private", &h, &json!({}), opts, &cancel)
            .await
            .is_err()
    );
    cancel.store(true, Ordering::Release);
    assert_eq!(
        handlers
            .run("cancelled", &h, &json!({}), options(), &cancel)
            .await
            .unwrap()["cancelled"],
        true
    );
    assert!(!marker.exists());
}
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
        s.split_once(") ")
            .is_some_and(|(_, rest)| !rest.starts_with(['Z', 'X', 'x']))
    })
}
#[cfg(target_os = "linux")]
async fn gone(pid: u32) {
    let until = Instant::now() + Duration::from_secs(2);
    while alive(pid) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !alive(pid),
        "owned descendant {pid} survived: {}",
        fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default()
    );
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn exited_leader_descendants_remain_bounded_and_owned() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    for pipes in [false, true] {
        let marker = temp.0.join(if pipes { "pipes" } else { "ignore" });
        let started = Instant::now();
        let out = handlers
            .run(
                "tree",
                &command(
                    "descendant",
                    &[
                        if pipes {
                            "pipes".into()
                        } else {
                            "ignore".into()
                        },
                        marker.to_string_lossy().into_owned(),
                    ],
                ),
                &json!({}),
                options(),
                &AtomicBool::new(false),
            )
            .await
            .unwrap();
        let pid = fs::read_to_string(marker).unwrap().parse().unwrap();
        gone(pid).await;
        if pipes {
            assert_eq!(out["timedOut"], true);
            assert!(out["code"].is_null());
            assert!(started.elapsed() < Duration::from_secs(3));
        } else {
            assert_eq!(out["code"], 0);
        }
    }
}
#[cfg(unix)]
#[tokio::test]
async fn cancel_duplicate_owner_shutdown_and_spawn_failure_are_safe() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    let worker = handlers.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let ext = cancel.clone();
    let task = tokio::spawn(async move {
        worker
            .run("same", &command("sleep", &[]), &json!({}), options(), &ext)
            .await
    });
    tokio::time::sleep(Duration::from_millis(80)).await;
    assert!(
        handlers
            .run(
                "same",
                &command("inspect", &[]),
                &json!({}),
                options(),
                &AtomicBool::new(false)
            )
            .await
            .is_err()
    );
    handlers.cancel("same");
    assert_eq!(task.await.unwrap().unwrap()["cancelled"], true);
    let missing=handlers.run("missing",&json!({"type":"command","command":"scoria-nonexistent-owned-fixture-executable","args":[]}),&json!({}),options(),&AtomicBool::new(false)).await.unwrap();
    assert!(missing["code"].is_null());
    assert!(missing["error"].as_str().unwrap().contains("was not found"));
    handlers.shutdown().await;
    assert!(
        handlers
            .run(
                "stopped",
                &command("inspect", &[]),
                &json!({}),
                options(),
                &AtomicBool::new(false)
            )
            .await
            .is_err()
    );
}

fn peer(
    count: usize,
    status: u16,
    body: Vec<u8>,
    delay: Duration,
) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    encoded_peer(count, status, body, delay, "")
}
fn encoded_peer(
    count: usize,
    status: u16,
    body: Vec<u8>,
    delay: Duration,
    encoding: &str,
) -> (String, std::thread::JoinHandle<Vec<Value>>) {
    use std::io::{Read, Write};
    let encoding = if encoding.is_empty() {
        String::new()
    } else {
        format!("Content-Encoding: {encoding}\r\n")
    };
    let socket = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = format!("http://{}/owned-rule", socket.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let mut requests = vec![];
        for _ in 0..count {
            let (mut stream, _) = socket.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = vec![];
            let mut buf = [0; 8192];
            let header_end = loop {
                let n = stream.read(&mut buf).unwrap();
                assert_ne!(n, 0);
                bytes.extend_from_slice(&buf[..n]);
                if let Some(at) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                    break at + 4;
                }
                assert!(bytes.len() < 65536);
            };
            let text = String::from_utf8_lossy(&bytes[..header_end]);
            let mut lines = text.split("\r\n");
            let method = lines.next().unwrap().split(' ').next().unwrap().to_owned();
            let headers = lines
                .filter_map(|line| line.split_once(':'))
                .map(|(name, value)| (name.to_lowercase(), value.trim().to_owned()))
                .collect::<BTreeMap<_, _>>();
            let len = headers
                .get("content-length")
                .unwrap()
                .parse::<usize>()
                .unwrap();
            while bytes.len() - header_end < len {
                let n = stream.read(&mut buf).unwrap();
                assert_ne!(n, 0);
                bytes.extend_from_slice(&buf[..n]);
            }
            let selected = headers
                .into_iter()
                .filter(|(key, _)| {
                    key == "content-type"
                        || key.starts_with("x-")
                        || key == "__proto__"
                        || key.bytes().all(|b| b.is_ascii_digit())
                })
                .collect::<BTreeMap<_, _>>();
            requests.push(json!({"method":method,"headers":selected,"body":serde_json::from_slice::<Value>(&bytes[header_end..header_end+len]).unwrap()}));
            std::thread::sleep(delay);
            let head = format!(
                "HTTP/1.1 {status} Owned\r\nContent-Length: {}\r\n{encoding}Connection: close\r\n\r\n",
                body.len()
            );
            if stream.write_all(head.as_bytes()).is_ok() {
                let _ = stream.write_all(&body);
            }
        }
        requests
    });
    (address, thread)
}
#[tokio::test]
async fn http_post_headers_environment_and_error_body_match_actual_source() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    let response = "\u{feff}é😀 denied".as_bytes().to_vec();
    let (url, server) = peer(2, 403, response, Duration::ZERO);
    let handler = json!({"type":"http","url":url,"headers":{"CONTENT-TYPE":"custom","X-Visible":"$VISIBLE/${VISIBLE}","X-Extra":"${EXTRA}","X-Root":"${CLAUDE_PROJECT_DIR}","X-Escaped":"$VISIBLE} ${MISSING} $UNDER"},"allowedEnvVars":["VISIBLE","EXTRA","CLAUDE_PROJECT_DIR"],"timeout":2});
    let input = json!({"moment":"Stop","text":"é😀","float":2.0,"numeric":{"10":"ten","2":"two"}});
    let cwd = temp.0.join("project");
    let env = BTreeMap::from([
        ("VISIBLE", "ambient"),
        ("ELECTRON_BAD", "removed"),
        ("npm_bad", "removed"),
    ]);
    let request = json!({"mode":"run","handler":handler,"input":input,"env":env,"options":{"cwd":cwd,"env":{"EXTRA":"must not reach HTTP"}}});
    let output = std::process::Command::new("node")
        .arg(root().join("rust/app/tests/support/rules-backend.cjs"))
        .arg(root())
        .arg(&temp.0)
        .arg(request.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    expected.as_object_mut().unwrap().remove("ms");
    let mut opts = options();
    opts.cwd = Some(cwd);
    opts.env
        .insert("EXTRA".into(), "must not reach HTTP".into());
    let mut actual = handlers
        .run("http", &handler, &input, opts, &AtomicBool::new(false))
        .await
        .unwrap();
    actual.as_object_mut().unwrap().remove("ms");
    assert_eq!(actual, expected);
    let requests = server.join().unwrap();
    assert_eq!(requests[0], requests[1]);
    assert_eq!(requests[1]["method"], "POST");
    assert_eq!(requests[1]["headers"]["x-extra"], "");
    assert_eq!(
        requests[1]["headers"]["content-type"],
        "application/json, custom"
    );
}
#[tokio::test]
async fn http_streaming_cap_abort_and_timeout_are_bounded() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    let (url, server) = peer(
        1,
        200,
        ["\u{feff}".as_bytes(), "x".repeat(70000).as_bytes()].concat(),
        Duration::ZERO,
    );
    let out = handlers
        .run(
            "large",
            &json!({"type":"http","url":url}),
            &json!({}),
            options(),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    assert_eq!(out["stdout"].as_str().unwrap().len(), 65536);
    assert_eq!(out["code"], 0);
    server.join().unwrap();
    for external in [false, true] {
        let (url, server) = peer(1, 200, b"too late".to_vec(), Duration::from_millis(1200));
        let worker = handlers.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let ext = cancel.clone();
        let task = tokio::spawn(async move {
            worker
                .run(
                    "slow",
                    &json!({"type":"http","url":url,"timeout":1}),
                    &json!({}),
                    options(),
                    &ext,
                )
                .await
        });
        if external {
            tokio::time::sleep(Duration::from_millis(80)).await;
            cancel.store(true, Ordering::Release);
        }
        let out = task.await.unwrap().unwrap();
        assert_eq!(out["timedOut"], true);
        assert_eq!(out["error"], "timed out");
        assert_eq!(out["cancelled"], external);
        assert_eq!(out["stdout"], "");
        server.join().unwrap();
    }
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn actual_source_waits_for_inherited_pipes_after_its_timeout() {
    let temp = Temp::new();
    let marker = temp.0.join("source-descendant");
    let handler = command(
        "descendant",
        &[
            "pipes".into(),
            marker.to_string_lossy().into_owned(),
            "2000".into(),
        ],
    );
    let request =
        json!({"mode":"run","handler":handler,"input":{},"env":{},"options":{"cwd":temp.0}});
    let output = std::process::Command::new("node")
        .arg(root().join("rust/app/tests/support/rules-backend.cjs"))
        .arg(root())
        .arg(&temp.0)
        .arg(request.to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let source: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(source["timedOut"], true);
    assert!(source["ms"].as_u64().unwrap() >= 1800);
    gone(fs::read_to_string(&marker).unwrap().parse().unwrap()).await;
    let handlers = temp.handlers();
    let native = handlers
        .run(
            "same-owned-fixture",
            &handler,
            &json!({}),
            options(),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    assert_eq!(native["timedOut"], true);
    assert!(native["ms"].as_u64().unwrap() < 1800);
    gone(fs::read_to_string(marker).unwrap().parse().unwrap()).await;
}
#[cfg(target_os = "linux")]
#[tokio::test]
async fn active_shutdown_and_dropped_handler_futures_stop_their_process_groups() {
    let temp = Temp::new();
    for drop_future in [false, true] {
        let handlers = temp.handlers();
        let worker = handlers.clone();
        let marker = temp.0.join(if drop_future { "drop" } else { "shutdown" });
        let path = marker.to_string_lossy().into_owned();
        let task = tokio::spawn(async move {
            worker
                .run(
                    "owned",
                    &command("sleep", &[path]),
                    &json!({}),
                    options(),
                    &AtomicBool::new(false),
                )
                .await
        });
        let until = Instant::now() + Duration::from_secs(3);
        while !marker.exists() && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let pid = fs::read_to_string(marker).unwrap().parse().unwrap();
        if drop_future {
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
            handlers.shutdown().await;
        } else {
            handlers.shutdown().await;
            assert_eq!(task.await.unwrap().unwrap()["cancelled"], true);
        }
        gone(pid).await;
    }
}
#[tokio::test]
async fn http_stalled_body_never_allows_a_retained_prefix_before_completion() {
    use std::io::{Read, Write};
    let temp = Temp::new();
    let handlers = temp.handlers();
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut buf = [0; 1024];
        while !bytes.windows(4).any(|s| s == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            assert_ne!(n, 0);
            bytes.extend_from_slice(&buf[..n]);
        }
        stream
            .write_all(
                b"HTTP/1.1 200 Owned\r\nContent-Length: 999999999\r\nConnection: close\r\n\r\n",
            )
            .unwrap();
        stream
            .write_all(
                b"{\"continue\":true,\"hookSpecificOutput\":{\"permissionDecision\":\"allow\"}}",
            )
            .unwrap();
        stream.write_all(&vec![b' '; 70000]).unwrap();
        std::thread::sleep(Duration::from_millis(1200));
    });
    let out = handlers
        .run(
            "bounded-body",
            &json!({"type":"http","url":url,"timeout":1}),
            &json!({}),
            options(),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    assert!(out["code"].is_null());
    assert_eq!(out["stdout"], "");
    assert_eq!(out["timedOut"], true);
    server.join().unwrap();
}
#[tokio::test]
async fn http_url_credentials_are_rejected_before_any_request() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    let socket = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    socket.set_nonblocking(true).unwrap();
    let url = format!("http://user:secret@{}", socket.local_addr().unwrap());
    let handler = json!({"type":"http","url":url});
    let out = handlers
        .run(
            "credentials",
            &handler,
            &json!({}),
            options(),
            &AtomicBool::new(false),
        )
        .await
        .unwrap();
    assert!(out["code"].is_null());
    assert!(out["error"].as_str().unwrap().contains("credentials"));
    let request = json!({"mode":"run","handler":handler,"input":{},"env":{},"options":{}});
    let output = std::process::Command::new("node")
        .arg(root().join("rust/app/tests/support/rules-backend.cjs"))
        .arg(root())
        .arg(&temp.0)
        .arg(request.to_string())
        .output()
        .unwrap();
    assert!(output.status.success());
    let source: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(source["code"].is_null());
    assert!(source["error"].as_str().unwrap().contains("credentials"));
    assert_eq!(
        socket.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
#[tokio::test]
async fn compressed_http_responses_cap_decoded_text_like_actual_source() {
    use base64::Engine;
    let temp = Temp::new();
    let output = std::process::Command::new("node")
        .arg(root().join("rust/app/tests/support/rules-backend.cjs"))
        .arg(root())
        .arg(&temp.0)
        .arg(json!({"mode":"compressed","prefix":"\u{feff}é😀","count":5*1024*1024}).to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let encoded: Value = serde_json::from_slice(&output.stdout).unwrap();
    let handlers = temp.handlers();
    for encoding in ["gzip", "deflate", "br"] {
        let body = base64::engine::general_purpose::STANDARD
            .decode(encoded[encoding].as_str().unwrap())
            .unwrap();
        assert!(body.len() < 65536);
        let (url, server) = encoded_peer(2, 200, body, Duration::ZERO, encoding);
        let handler = json!({"type":"http","url":url,"timeout":5});
        let request = json!({"mode":"run","handler":handler,"input":{},"env":{},"options":{}});
        let output = std::process::Command::new("node")
            .arg(root().join("rust/app/tests/support/rules-backend.cjs"))
            .arg(root())
            .arg(&temp.0)
            .arg(request.to_string())
            .output()
            .unwrap();
        assert!(output.status.success());
        let source: Value = serde_json::from_slice(&output.stdout).unwrap();
        let native = handlers
            .run(
                encoding,
                &handler,
                &json!({}),
                options(),
                &AtomicBool::new(false),
            )
            .await
            .unwrap();
        assert_eq!(native["code"], 0, "{encoding}: {native}");
        assert_eq!(native["stdout"], source["stdout"], "{encoding}");
        assert_eq!(
            native["stdout"].as_str().unwrap().encode_utf16().count(),
            65536
        );
        server.join().unwrap();
    }
}
#[tokio::test]
async fn header_value_coercion_and_object_entries_match_source() {
    let temp = Temp::new();
    let handlers = temp.handlers();
    for headers in [
        Value::Null,
        json!(["é", true]),
        json!("ab"),
        json!({"__proto__":"ignored","X-Object":{"n":1},"X-Array":[1,null,"x"]}),
        json!({"Content-Type":false}),
    ] {
        let (url, server) = peer(2, 200, b"ok".to_vec(), Duration::ZERO);
        let handler = json!({"type":"http","url":url,"headers":headers});
        let request = json!({"mode":"run","handler":handler,"input":{},"env":{},"options":{}});
        let output = std::process::Command::new("node")
            .arg(root().join("rust/app/tests/support/rules-backend.cjs"))
            .arg(root())
            .arg(&temp.0)
            .arg(request.to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let source: Value = serde_json::from_slice(&output.stdout).unwrap();
        let native = handlers
            .run(
                "coercion",
                &handler,
                &json!({}),
                options(),
                &AtomicBool::new(false),
            )
            .await
            .unwrap();
        assert_eq!(native["code"], source["code"]);
        assert_eq!(native["stdout"], source["stdout"]);
        let requests = server.join().unwrap();
        assert_eq!(requests[0], requests[1]);
    }
}
