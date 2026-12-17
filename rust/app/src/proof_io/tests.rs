use super::*;
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    sync::atomic::AtomicUsize,
    time::Duration,
};
struct Fixture {
    root: PathBuf,
    workspace: PathBuf,
    private: PathBuf,
    cancel: Arc<AtomicBool>,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-proof-test-{}", uuid::Uuid::new_v4()));
        let workspace = root.join("project");
        let private = workspace.join("private");
        fs::create_dir_all(&private).unwrap();
        Self {
            root,
            workspace,
            private,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }
    fn host(&self) -> Host<'_> {
        Host {
            workspace: self.workspace.clone(),
            private: self.private.clone(),
            control: Control {
                cancel: self.cancel.clone(),
                deadline: Instant::now() + Duration::from_secs(10),
            },
            callbacks: Callbacks::default(),
            failure: Mutex::new(None),
            request_cancel: &self.cancel,
            bytes: std::sync::atomic::AtomicU64::new(0),
            pdf_tools: pdf::Programs::default(),
        }
    }
    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.workspace.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn oracle(jobs: Value) -> Value {
    let mut child = Command::new("node")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/support/proof_io.cjs"
        ))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&jobs).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
fn observe(host: &Host<'_>, kind: &str, args: Value) -> Result<Value> {
    crate::commands::runtime().block_on(host.call(kind, args))
}
fn zip(parts: &[(&str, &str)], deflate: bool) -> Vec<u8> {
    let mut output = vec![];
    let mut central = vec![];
    for (name, text) in parts {
        let offset = output.len() as u32;
        let data = if deflate {
            let mut writer =
                flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default());
            writer.write_all(text.as_bytes()).unwrap();
            writer.finish().unwrap()
        } else {
            text.as_bytes().to_vec()
        };
        let crc = crc32fast::hash(text.as_bytes());
        let method = if deflate { 8u16 } else { 0 };
        output.extend_from_slice(&0x04034b50u32.to_le_bytes());
        output.extend_from_slice(&20u16.to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(&method.to_le_bytes());
        output.extend_from_slice(&[0; 4]);
        output.extend_from_slice(&crc.to_le_bytes());
        output.extend_from_slice(&(data.len() as u32).to_le_bytes());
        output.extend_from_slice(&(text.len() as u32).to_le_bytes());
        output.extend_from_slice(&(name.len() as u16).to_le_bytes());
        output.extend_from_slice(&0u16.to_le_bytes());
        output.extend_from_slice(name.as_bytes());
        output.extend_from_slice(&data);
        central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(text.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let start = output.len() as u32;
    let len = central.len() as u32;
    output.extend_from_slice(&central);
    output.extend_from_slice(&0x06054b50u32.to_le_bytes());
    output.extend_from_slice(&[0; 4]);
    output.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    output.extend_from_slice(&(parts.len() as u16).to_le_bytes());
    output.extend_from_slice(&len.to_le_bytes());
    output.extend_from_slice(&start.to_le_bytes());
    output.extend_from_slice(&[0; 2]);
    output
}
#[test]
fn text_and_office_facts_match_unchanged_source() {
    let fixture = Fixture::new();
    let host = fixture.host();
    let mut files = vec![];
    for (name, text) in [
        (
            "notes.md",
            "# Café 世界\n\n## Two ###\n  hello\t world  don't co-operate 123\n\n\nend",
        ),
        (
            "page.html",
            "<h1>One &amp; &#x4e16;</h1><script>bad()</script><style>hidden</style><p>words&nbsp;here</p>",
        ),
        ("sheet.csv", "a,b\r\n1,2\r\n\r\n3,4"),
        ("utf.txt", "😀 café 한글 é Кириллица ".repeat(900).leak()),
        ("binary.dat", "ok\0bad"),
    ] {
        files.push(fixture.write(name, text));
    }
    for deflate in [false, true] {
        files.push(fixture.write(&format!("word-{deflate}.docx"),zip(&[("word/document.xml","<w:document><w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Heading &amp; 世界</w:t></w:r></w:p><w:p><w:r><w:t xml:space=\"preserve\">Second </w:t><w:t>line</w:t></w:r></w:p></w:document>"),("docProps/app.xml","<Pages>4</Pages>")],deflate)));
        files.push(fixture.write(
            &format!("deck-{deflate}.pptx"),
            zip(
                &[
                    ("ppt/slides/slide10.xml", "<a:t>Ten</a:t><a:t>last</a:t>"),
                    (
                        "ppt/slides/slide2.xml",
                        "<a:t>Two</a:t><a:t>first &#39; yes</a:t>",
                    ),
                ],
                deflate,
            ),
        ));
        files.push(fixture.write(
            &format!("book-{deflate}.xlsx"),
            zip(
                &[
                    (
                        "xl/workbook.xml",
                        "<sheet name=\"One &amp; two\"/><sheet name=\"世界\"/>",
                    ),
                    ("xl/worksheets/sheet1.xml", "<row r=\"1\"/><row/><row >"),
                    ("xl/worksheets/sheet2.xml", "<row>"),
                    (
                        "xl/sharedStrings.xml",
                        "<t>cell &lt;x&gt;</t><t xml:space=\"preserve\"> café </t>",
                    ),
                ],
                deflate,
            ),
        ));
    }
    files.push(fixture.write("broken.docx", b"not an archive"));
    let jobs = json!(
        files
            .iter()
            .map(|path| json!({"kind":"facts","args":[path]}))
            .collect::<Vec<_>>()
    );
    let expected = oracle(jobs);
    for (k, file) in files.iter().enumerate() {
        assert_eq!(
            observe(&host, "facts", json!(file)).unwrap(),
            expected[k],
            "{}",
            file.display()
        );
    }
}
#[test]
fn invalid_numeric_entities_are_source_unreadable_and_surrogates_are_explicit() {
    let fixture = Fixture::new();
    let host = fixture.host();
    let mut files = vec![];
    for (name, text) in [
        ("hex.html", "<h1>&#x110000;</h1>"),
        ("decimal.html", "<p>&#1114112;</p>"),
        ("overflow.html", "<p>&#999999999999999999999999;</p>"),
        (
            "valid.html",
            "<h1>&#x10ffff; &#55296;&#56320; &Unknown;</h1>",
        ),
    ] {
        files.push(fixture.write(name, text));
    }
    files.push(fixture.write(
        "invalid.docx",
        zip(
            &[("word/document.xml", "<w:p><w:t>&#x110000;</w:t></w:p>")],
            true,
        ),
    ));
    files.push(fixture.write(
        "split.docx",
        zip(
            &[(
                "word/document.xml",
                "<w:p><w:t>&am</w:t><w:t>p; &#55296;</w:t><w:t>&#56320;</w:t></w:p>",
            )],
            true,
        ),
    ));
    let expected = oracle(json!(
        files
            .iter()
            .map(|file| json!({"kind":"facts","args":[file]}))
            .collect::<Vec<_>>()
    ));
    for (k, file) in files.iter().enumerate() {
        assert_eq!(
            observe(&host, "facts", json!(file)).unwrap(),
            expected[k],
            "{}",
            file.display()
        );
    }
    let surrogate = fixture.write("surrogate.html", "<p>&#xD800;</p>");
    let source = oracle(json!([{"kind":"factsUnits","args":[surrogate]}]));
    assert_eq!(source[0]["textUnits"], json!([0xd800]));
    let native = observe(&host, "facts", json!(surrogate)).unwrap();
    assert_eq!(native["text"], "");
    assert_eq!(native["words"], source[0]["words"]);
}
#[test]
fn project_scripts_runners_test_names_and_heavy_directories_match_source() {
    for (runner, lock) in [
        ("npm", ""),
        ("pnpm", "pnpm-lock.yaml"),
        ("yarn", "yarn.lock"),
        ("bun", "bun.lock"),
    ] {
        let fixture = Fixture::new();
        if !lock.is_empty() {
            fixture.write(lock, "");
        }
        fixture.write(
            "package.json",
            r#"{"scripts":{"test":"echo yes","build":"x","typecheck":"x","lint":"x","check":"x"}}"#,
        );
        fixture.write("pyproject.toml", "[tool.pytest.ini_options]");
        fixture.write("Cargo.toml", "");
        fixture.write("go.mod", "");
        fixture.write("Makefile", "test:\n\tno execution");
        fixture.write("src/thing.test.ts", "");
        let got = observe(&fixture.host(), "project", Value::Null).unwrap();
        assert_eq!(
            got,
            oracle(json!([{"kind":"project","args":[fixture.workspace]}]))[0]
        );
        assert_eq!(got["checks"][0], format!("{runner} test"));
    }
    for name in [
        "node_modules/tests/a.js",
        ".hidden/tests/a.js",
        "build/a.test.js",
        "one/two/three/four/five/test_a.py",
    ] {
        let fixture = Fixture::new();
        fixture.write(name, "");
        fixture.write(
            "package.json",
            r#"{"scripts":{"test":"echo Error: no test specified && exit 1"}}"#,
        );
        assert_eq!(
            observe(&fixture.host(), "project", Value::Null).unwrap(),
            oracle(json!([{"kind":"project","args":[fixture.workspace]}]))[0]
        );
    }
}
#[test]
fn private_aliases_overflow_cancel_and_missing_renderer_fail_closed() {
    let fixture = Fixture::new();
    fixture.write("private/secret.txt", "secret");
    let host = fixture.host();
    assert!(observe(&host, "facts", json!(fixture.private.join("secret.txt"))).is_err());
    assert!(observe(&host, "facts", json!(fixture.root.join("outside.txt"))).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&fixture.private, fixture.workspace.join("alias")).unwrap();
        assert!(
            observe(
                &host,
                "facts",
                json!(fixture.workspace.join("alias/secret.txt"))
            )
            .is_err()
        );
    }
    assert!(!allowed("https://example.com/", &fixture.workspace, &fixture.private).unwrap());
    assert!(allowed("http://[::1]:1234/", &fixture.workspace, &fixture.private).unwrap());
    let page = fixture.write("index.html", "<h1>yes</h1>");
    let url = reqwest::Url::from_file_path(page).unwrap();
    assert_eq!(
        observe(&host, "glimpse", json!({"url":url.as_str()})).unwrap()["ok"],
        false
    );
    assert!(host.has("glimpse"));
    assert!(!host.has("judge"));
    host.bytes.store(256 * 1024 * 1024, Ordering::Relaxed);
    assert!(observe(&host, "facts", json!(fixture.write("one.txt", "x"))).is_err());
    fixture.cancel.store(true, Ordering::Release);
    assert!(observe(&host, "project", Value::Null).is_err());
}
#[test]
fn source_preview_admission_missing_directory_and_oversize_facts_match() {
    let fixture = Fixture::new();
    let host = fixture.host();
    let html = fixture.write("sub/page.html", "yes");
    let txt = fixture.write("sub/page.txt", "yes");
    let huge = fixture.write("huge.txt", "");
    fs::OpenOptions::new()
        .write(true)
        .open(&huge)
        .unwrap()
        .set_len(30 * 1024 * 1024 + 1)
        .unwrap();
    let files = [
        fixture.workspace.clone(),
        fixture.workspace.join("missing.txt"),
        huge,
    ];
    let expected = oracle(json!(
        files
            .iter()
            .map(|file| json!({"kind":"facts","args":[file]}))
            .collect::<Vec<_>>()
    ));
    for (k, file) in files.iter().enumerate() {
        assert_eq!(observe(&host, "facts", json!(file)).unwrap(), expected[k]);
    }
    let addresses = vec![
        "https://localhost:8443/a".into(),
        "http://127.0.0.1/".into(),
        "http://[::1]:8080/".into(),
        "http://127.1/".into(),
        "http://LOCALHOST/a".into(),
        "http://127.0.0.1.evil/a".into(),
        "https://example.com/".into(),
        "javascript:alert(1)".into(),
        "not a URL".into(),
        reqwest::Url::from_file_path(html).unwrap().to_string(),
        reqwest::Url::from_file_path(txt).unwrap().to_string(),
        reqwest::Url::from_file_path(&fixture.workspace)
            .unwrap()
            .to_string(),
    ];
    let expected = oracle(json!(
        addresses
            .iter()
            .map(|url| json!({"kind":"allowed","args":[url,fixture.workspace]}))
            .collect::<Vec<_>>()
    ));
    for (k, url) in addresses.iter().enumerate() {
        assert_eq!(
            allowed(url, &fixture.workspace, &fixture.private).unwrap(),
            !expected[k].as_str().unwrap().is_empty(),
            "{url}"
        );
    }
}
#[test]
fn bounded_archive_refuses_inflation_overflow() {
    let fixture = Fixture::new();
    let bytes = zip(
        &[("word/document.xml", &"x".repeat(20 * 1024 * 1024 + 1))],
        true,
    );
    let path = fixture.write("large.docx", &bytes);
    assert_eq!(
        observe(&fixture.host(), "facts", json!(path)).unwrap()["unreadable"],
        true
    );
    let mut forged = bytes;
    let central = forged
        .windows(4)
        .position(|w| w == 0x02014b50u32.to_le_bytes())
        .unwrap();
    forged[central + 24..central + 28].copy_from_slice(&1u32.to_le_bytes());
    let path = fixture.write("forged.docx", forged);
    assert_eq!(
        observe(&fixture.host(), "facts", json!(path)).unwrap(),
        oracle(json!([{"kind":"facts","args":[path]}]))[0]
    );
}
struct PendingDrop(Arc<AtomicUsize>);
impl Future for PendingDrop {
    type Output = Result<Value>;
    fn poll(self: Pin<&mut Self>, _: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> {
        std::task::Poll::Pending
    }
}
impl Drop for PendingDrop {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
#[test]
fn pending_callback_is_dropped_on_deadline_without_detached_work() {
    let fixture = Fixture::new();
    let drops = Arc::new(AtomicUsize::new(0));
    let mut host = fixture.host();
    host.control.deadline = Instant::now() + Duration::from_millis(30);
    let count = drops.clone();
    host.callbacks.glimpse = Some(Arc::new(move |_, _| Box::pin(PendingDrop(count.clone()))));
    let done=crate::commands::runtime().block_on(async{let future=host.call("glimpse",json!({"url":"http://localhost/"}));tokio::pin!(future);tokio::select!{v=&mut future=>v,_=tokio::time::sleep(Duration::from_millis(50))=>Err(anyhow::anyhow!("deadline"))}});
    assert!(done.is_err());
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}
#[test]
fn factory_refuses_missing_preview_and_cancel_does_not_commit_journal() {
    let fixture = Fixture::new();
    let path = fixture.write("index.html", "<h1>Ready</h1>");
    let handler = handler(
        fixture.workspace.clone(),
        fixture.private.clone(),
        fixture.cancel.clone(),
        Callbacks::default(),
    )
    .unwrap();
    let mut journal = proof::Journal::default();
    journal.begin();
    journal.note(&[json!({"kind":"change","path":path,"shown":"index.html","how":"added","by":"tool","lines":3})]);
    let step = json!(1);
    let value = handler(ProofRequest {
        journal: &mut journal,
        step: &step,
        context: proof::GateContext {
            last: false,
            texts: &[],
            given: &[],
            vision: false,
            cancel: &fixture.cancel,
            deadline: Instant::now() + Duration::from_secs(5),
        },
    })
    .unwrap();
    assert!(
        value["refuse"]
            .as_str()
            .unwrap()
            .contains("No owned page renderer")
    );
    let before =
        json!({"shown":journal.shown,"seen":journal.seen,"step":journal.step,"log":journal.log});
    fixture.cancel.store(true, Ordering::Release);
    assert!(
        handler(ProofRequest {
            journal: &mut journal,
            step: &step,
            context: proof::GateContext {
                last: false,
                texts: &[],
                given: &[],
                vision: false,
                cancel: &fixture.cancel,
                deadline: Instant::now() + Duration::from_secs(5)
            }
        })
        .is_err()
    );
    assert_eq!(
        before,
        json!({"shown":journal.shown,"seen":journal.seen,"step":journal.step,"log":journal.log})
    );
}
#[test]
fn scoped_blocking_relay_cancels_and_joins_on_deadline_and_unwind() {
    let fixture = Fixture::new();
    let mut control = fixture.host().control;
    control.deadline = Instant::now() + Duration::from_millis(30);
    let observed = AtomicBool::new(false);
    assert!(
        control
            .blocking(|cancel| {
                while !cancel.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(2));
                }
                observed.store(true, Ordering::Release);
                Ok(())
            })
            .is_err()
    );
    assert!(observed.load(Ordering::Acquire));
    control.deadline = Instant::now() + Duration::from_secs(5);
    let started = Instant::now();
    assert!(
        std::panic::catch_unwind(|| control.blocking::<()>(|_| panic!("owned fixture unwind")))
            .is_err()
    );
    assert!(started.elapsed() < Duration::from_millis(200));
}
#[cfg(unix)]
#[test]
fn owned_pdf_processes_are_killed_and_reaped_on_cancel_and_file_overflow() {
    use std::os::unix::fs::PermissionsExt;
    for mode in ["cancel", "overflow"] {
        let fixture = Fixture::new();
        let pid = fixture.root.join("pid");
        let output = fixture.root.join("output");
        let program=fixture.write("owned-converter",b"#!/usr/bin/python3\nimport os,sys,time\nopen(sys.argv[1],'w').write(str(os.getpid()))\nif sys.argv[3]=='overflow': open(sys.argv[2],'wb').write(b'x'*4096)\nwhile True: time.sleep(.01)\n");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        let host = fixture.host();
        let signal = fixture.cancel.clone();
        let ready = pid.clone();
        let canceller = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !ready.exists() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            if mode == "cancel" {
                signal.store(true, Ordering::Release);
            }
        });
        let result = crate::commands::runtime().block_on(pdf::run(
            &host,
            &program,
            vec![
                pid.as_os_str().into(),
                output.as_os_str().into(),
                mode.into(),
            ],
            Some(&output),
            1024,
        ));
        canceller.join().unwrap();
        assert!(result.is_err(), "{mode}");
        let pid = fs::read_to_string(pid).unwrap().parse::<i32>().unwrap();
        let deadline = Instant::now() + Duration::from_secs(3);
        while nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None).is_ok()
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid), None),
            Err(nix::errno::Errno::ESRCH),
            "owned converter must be reaped: {mode}"
        );
    }
}
#[cfg(unix)]
#[test]
fn owned_pdf_fixture_uses_bounded_text_and_first_two_labeled_page_pictures() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let pdf = fixture.write("report.pdf", "%PDF-1.4\nowned fixture");
    let jpeg = fixture.root.join("picture.jpg");
    let image = image::RgbImage::from_pixel(2, 3, image::Rgb([120, 130, 140]));
    image::codecs::jpeg::JpegEncoder::new_with_quality(fs::File::create(&jpeg).unwrap(), 85)
        .encode_image(&image)
        .unwrap();
    let script = format!(
        "#!/usr/bin/python3\nimport sys,shutil,json\na=sys.argv[1:]\nwith open({:?},'a') as f:f.write(json.dumps(a)+'\\n')\nif '-enc' in a: open(a[-1],'w').write('Hello \\r\\n\\nWorld')\nelif '-jpeg' in a: shutil.copyfile({:?},a[-1]+'.jpg')\nelse: print('Pages: 3')\n",
        fixture.root.join("calls").to_string_lossy(),
        jpeg.to_string_lossy()
    );
    let executable = fixture.write("owned-pdf-tool", script);
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let mut host = fixture.host();
    host.pdf_tools = pdf::Programs {
        info: executable.clone(),
        text: executable.clone(),
        picture: executable,
    };
    let facts = observe(&host, "facts", json!(pdf)).unwrap();
    assert_eq!(facts["pages"], 3);
    assert_eq!(facts["text"], "Hello\n\nWorld");
    let value = observe(&host, "pdf", json!(pdf)).unwrap();
    let images = value["images"].as_array().unwrap();
    assert_eq!(images.len(), 2);
    for (page, image) in images.iter().enumerate() {
        assert_eq!(image["label"], format!("Page {} of report.pdf", page + 1));
        assert!(
            image["url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/jpeg;base64,")
        );
    }
    let calls = fs::read_to_string(fixture.root.join("calls"))
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str::<Vec<String>>(s).unwrap())
        .collect::<Vec<_>>();
    let pictures = calls
        .iter()
        .filter(|a| a.contains(&"-jpeg".to_owned()))
        .collect::<Vec<_>>();
    assert_eq!(pictures.len(), 2);
    assert_eq!(pictures[0][..4], ["-f", "1", "-l", "1"]);
    assert_eq!(pictures[1][..4], ["-f", "2", "-l", "2"]);
    for call in pictures {
        let output = PathBuf::from(call.last().unwrap()).with_extension("jpg");
        assert!(!output.exists(), "owned temporary page must be removed");
    }
}
#[test]
fn unreadable_pdf_optional_pictures_follow_source_but_private_admission_is_fatal() {
    let fixture = Fixture::new();
    let path = fixture.write("unreadable.pdf", "not a PDF despite the filename");
    let mut host = fixture.host();
    host.pdf_tools = pdf::Programs {
        info: fixture.root.join("missing-info"),
        text: fixture.root.join("missing-text"),
        picture: fixture.root.join("missing-picture"),
    };
    assert_eq!(
        observe(&host, "facts", json!(path)).unwrap(),
        oracle(json!([{"kind":"facts","args":[path]}]))[0]
    );
    assert_eq!(observe(&host, "pdf", json!(path)).unwrap(), Value::Null);
    assert!(
        observe(
            &host,
            "pdf",
            json!(fixture.write("private/hidden.pdf", "not PDF"))
        )
        .is_err()
    );
}
#[cfg(unix)]
#[test]
fn pdf_read_limits_are_typed_and_never_become_unreadable_or_missing_pictures() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let path = fixture.write("budget.pdf", "%PDF-1.4 owned");
    let program=fixture.write("budget-converter","#!/usr/bin/python3\nimport sys\na=sys.argv[1:]\nif '-enc' in a: open(a[-1],'w').write('exceeds remaining request budget')\nelse: print('Pages: 1')\n");
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    let mut host = fixture.host();
    host.pdf_tools = pdf::Programs {
        info: program.clone(),
        text: program.clone(),
        picture: program,
    };
    host.bytes.store(256 * 1024 * 1024 - 1, Ordering::Relaxed);
    let error = observe(&host, "facts", json!(path)).unwrap_err();
    assert!(error.is::<ReadLimit>(), "{error:#}");
    let error = observe(&host, "pdf", json!(path)).unwrap_err();
    assert!(error.is::<ReadLimit>(), "{error:#}");
}
