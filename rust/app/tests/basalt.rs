use scoria::{
    basalt::{BasaltManager, parse_prometheus, read_config_meta, scan_configs},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    thread,
    time::Duration,
};
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-basalt-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("bin")).unwrap();
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn config_discovery_uses_server_address_context_and_rejects_bad_ports() {
    let fixture = Fixture::new();
    let path = fixture.0.join("config.json");
    fs::write(&path,json!({"server":{"host":"0.0.0.0","port":9234},"models":[{"context":8192},{"max-context":65536}]}).to_string()).unwrap();
    fs::write(fixture.0.join("not-a-config.json"), "{\"theme\":\"dark\"}").unwrap();
    let config = read_config_meta(&path).unwrap().unwrap();
    assert_eq!(config.address, "http://127.0.0.1:9234");
    assert_eq!(config.max_context, 65536);
    assert_eq!(scan_configs(&fixture.0).unwrap().len(), 1);
    fs::write(&path, "{\"server\":{\"port\":70000}}").unwrap();
    assert!(read_config_meta(&path).is_err());
}
#[test]
fn prometheus_aggregates_series_and_ignores_nonfinite_samples() {
    let result = parse_prometheus(
        "# heading\nbasalt_decode_tokens_per_second{gpu=\"0\"} 12\nbasalt_decode_tokens_per_second{gpu=\"1\"} 14\nbasalt_gpu_temperature_celsius{gpu=\"0\"} 62\nbasalt_gpu_temperature_celsius{gpu=\"1\"} 67\nbasalt_time_to_first_token_seconds_sum 2\nbasalt_time_to_first_token_seconds_count 4\nbasalt_gpu_temperature_celsius NaN\n",
    );
    assert_eq!(result["decodeTps"], 26.);
    assert_eq!(result["gpuTempC"], 67.);
    assert_eq!(result["ttftAvgMs"], 500.);
}
#[test]
fn server_management_preserves_literal_routes_and_payloads() {
    let fixture = Fixture::new();
    let manager = BasaltManager::new(Store::new(fixture.0.join("store"))).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 2048];
            loop {
                let n = stream.read(&mut buffer).unwrap();
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(at) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..at]);
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|s| s.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= at + 4 + length {
                        let route = head
                            .lines()
                            .next()
                            .unwrap()
                            .split_whitespace()
                            .nth(1)
                            .unwrap()
                            .to_owned();
                        let body = if length == 0 {
                            Value::Null
                        } else {
                            serde_json::from_slice(&bytes[at + 4..at + 4 + length]).unwrap()
                        };
                        seen.push((route.clone(), body));
                        let reply = if route == "/tokenize" {
                            "{\"tokens\":[1,2,3]}"
                        } else {
                            "{}"
                        };
                        write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",reply.len(),reply).unwrap();
                        break;
                    }
                }
            }
        }
        seen
    });
    assert_eq!(
        manager.load_model(&address, Some("model-one")).unwrap()["ok"],
        true
    );
    assert_eq!(manager.unload_model(&address, None).unwrap()["ok"], true);
    assert_eq!(
        manager.set_vram(&address, Some(2048.4)).unwrap()["ok"],
        true
    );
    assert_eq!(manager.tokenize(&address, "hello").unwrap()["count"], 3);
    let seen = server.join().unwrap();
    assert_eq!(seen[0], ("/v1/load".into(), json!({"model":"model-one"})));
    assert_eq!(seen[1], ("/v1/unload".into(), json!({})));
    assert_eq!(seen[2], ("/v1/vram".into(), json!({"reserve_mib":2048.})));
    assert_eq!(seen[3], ("/tokenize".into(), json!({"content":"hello"})));
}
#[cfg(unix)]
#[test]
fn process_manager_launches_and_stops_only_its_mock_child() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let config = fixture.0.join("config.json");
    fs::write(
        &config,
        json!({"server":{"port":port},"models":[]}).to_string(),
    )
    .unwrap();
    let binary = fixture.0.join("bin/basalt");
    fs::write(&binary,"#!/usr/bin/env python3\nimport sys,json,http.server\nc=json.load(open(sys.argv[3]))\nclass H(http.server.BaseHTTPRequestHandler):\n def do_GET(self):\n  self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(b'{\"data\":[]}')\n def log_message(self,*a): pass\nprint('mock Basalt started',flush=True)\nhttp.server.HTTPServer(('127.0.0.1',c['server']['port']),H).serve_forever()\n").unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
    let manager = BasaltManager::new(Store::new(fixture.0.join("store"))).unwrap();
    manager
        .set_paths(fixture.0.to_str(), config.to_str())
        .unwrap();
    let started = manager.launch().unwrap();
    assert_ne!(started["pid"], 0);
    let mut running = false;
    for _ in 0..100 {
        if manager.status().unwrap()["state"] == "running" {
            running = true;
            break;
        }
        thread::sleep(Duration::from_millis(30));
    }
    assert!(running, "mock server did not start");
    let stopped = manager.stop().unwrap();
    assert_eq!(stopped["state"], "stopped");
    assert_eq!(stopped["pid"], 0);
    assert!(manager.stop().is_ok());
}
#[cfg(unix)]
#[test]
fn quit_shutdown_reaps_held_managers_and_rejects_new_launches() {
    const CHILD: &str = "SCORIA_OWNED_BASALT_SHUTDOWN_TEST";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "quit_shutdown_reaps_held_managers_and_rejects_new_launches",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let binary = fixture.0.join("bin/basalt");
    fs::write(
        &binary,
        "#!/usr/bin/env python3\nimport time\ntime.sleep(120)\n",
    )
    .unwrap();
    fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
    let config = fixture.0.join("owned.json");
    let owned_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    fs::write(
        &config,
        json!({"server":{"port":owned_listener.local_addr().unwrap().port()},"models":[]})
            .to_string(),
    )
    .unwrap();
    let manager =
        std::sync::Arc::new(BasaltManager::new(Store::new(fixture.0.join("store"))).unwrap());
    manager
        .set_paths(fixture.0.to_str(), config.to_str())
        .unwrap();
    let owner = manager.clone();
    let started = manager.launch().unwrap();
    let pid = started["pid"].as_u64().unwrap() as nix::libc::pid_t;
    assert!(pid > 0);
    let shutdown = scoria::basalt::prepare_shutdown();
    std::thread::spawn(move || shutdown.finish())
        .join()
        .unwrap();
    assert_eq!(
        unsafe { nix::libc::kill(pid, 0) },
        -1,
        "owned child survived quit shutdown"
    );
    assert_eq!(owner.status().unwrap()["pid"], 0);
    assert!(
        manager
            .launch()
            .unwrap_err()
            .to_string()
            .contains("shutting down")
    );
}
