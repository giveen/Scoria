use scoria::{
    chat_export::{self, Format, Labels, PrivateProfile},
    localization::Localizer,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

fn labels(language: &str) -> Labels {
    let locale = Localizer::new(language).unwrap();
    Labels {
        you: locale.t("export.you"),
        scoria: locale.t("export.scoria"),
        compacted: locale.t("export.compacted"),
    }
}

#[test]
fn transcript_html_filenames_and_save_payloads_match_actual_original_methods_in_all_locales() {
    let directory = PrivateProfile::new().unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let messages = json!([
        {"role":"system","content":"PRIVATE_SYSTEM_CONTEXT"},
        {"role":"user","text":"Question 火🦀\n## User heading","content":[{"type":"text","text":"PRIVATE_ATTACHMENT_CONTENT"}],"attachments":[{"name":"report.pdf","kind":"file"}]},
        {"role":"assistant","content":"Fallback must not duplicate steps","steps":[{"role":"assistant","content":"Reading <file> & checking it","tool_calls":[{"id":"r1","function":{"name":"read_file","arguments":"{}"}}],"native":[{"signature":"PRESERVE_NATIVE"}]},{"role":"tool","content":"PRIVATE_TOOL_OUTPUT"},{"role":"user","content":"PRIVATE_INTERNAL_NOTE"},{"role":"assistant","content":"Final **answer**\n```rust\nlet x = \"🦀\";\n```"}]},
        {"role":"compact","summary":"PRIVATE_SUMMARY"},
        {"role":"user","content":"Content fallback"},
        {"role":"assistant","content":"Next answer","steps":[]},
        {"role":"fork","from":"private-origin","title":"PRIVATE_FORK_METADATA"},
        {"role":"user","text":1.0},
        {"role":"assistant","content":[{"type":"text","text":"native-shaped content"}]},
        {"role":"assistant","content":"Not used when string steps has length","steps":"legacy invalid string"}
    ]);
    let names = [
        "",
        "Original chat",
        "東京🦀 résumé",
        "../../escape\nname",
        "..",
        "A_thing.2026-12-16",
        "a".repeat(100).as_str(),
    ]
    .map(str::to_owned);
    let mut dictionaries = serde_json::Map::new();
    for language in ["en", "it", "fr", "pt", "ru", "uk", "zh"] {
        dictionaries.insert(
            language.into(),
            json!(Localizer::new(language).unwrap().merged_dictionary()),
        );
    }
    let input = directory.path().join("input.json");
    fs::write(
        &input,
        serde_json::to_vec(&json!({"messages":messages,"names":names,"dictionaries":dictionaries}))
            .unwrap(),
    )
    .unwrap();
    let reference = directory.path().join("reference.cjs");
    fs::write(&reference,r#"const fs=require('node:fs'),vm=require('node:vm');
(async()=>{const source=fs.readFileSync(process.argv[2]+'/src/chat/chat.js','utf8'),input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const begin=source.indexOf(' transcriptOf(messages,'),end=source.indexOf(' async exportChat(',begin);
const scope={I18n:{t:key=>key},window:{openghost:{file:{saveText:payload=>({kind:'text',...payload}),savePdf:payload=>({kind:'pdf',...payload})}}}};vm.createContext(scope);
vm.runInContext('class Reference{'+source.slice(begin,end)+'};this.reference=new Reference;',scope);const output={};
for(const [language,dictionary]of Object.entries(input.dictionaries)){scope.I18n.t=key=>dictionary[key]??key;const md=scope.reference.transcriptOf(input.messages,'Original <chat> 🦀');const documents=[];for(const name of input.names)for(const format of ['md','html','pdf'])documents.push(await scope.reference.saveExport(name,format,md));output[language]={md,html:scope.reference.transcriptHtml(md),documents};}
const invalid=[[null],[{role:'assistant',steps:[null]}],[{role:'assistant',steps:[{tool_calls:[{}]}]}],[{role:'assistant',steps:[{tool_calls:true}]}]];
output.invalid=invalid.map(messages=>{try{scope.reference.transcriptOf(messages);return false;}catch{return true;}});console.log(JSON.stringify(output));})().catch(error=>{console.error(error);process.exitCode=1});"#).unwrap();
    let output = Command::new("node")
        .arg(&reference)
        .arg(&root)
        .arg(&input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Value = serde_json::from_slice(&output.stdout).unwrap();
    for language in ["en", "it", "fr", "pt", "ru", "uk", "zh"] {
        let md = chat_export::transcript(
            messages.as_array().unwrap(),
            "Original <chat> 🦀",
            &labels(language),
        )
        .unwrap();
        assert_eq!(md, original[language]["md"].as_str().unwrap());
        assert_eq!(
            chat_export::html(&md),
            original[language]["html"].as_str().unwrap()
        );
        assert!(!md.contains("PRIVATE_"));
        for (index, name) in names.iter().enumerate() {
            for (offset, format) in [Format::Markdown, Format::Html, Format::Pdf]
                .into_iter()
                .enumerate()
            {
                let doc = &original[language]["documents"][index * 3 + offset];
                assert_eq!(
                    chat_export::filename(name, format),
                    doc["defaultName"].as_str().unwrap()
                );
                if format == Format::Markdown {
                    assert_eq!(md, doc["content"].as_str().unwrap());
                } else {
                    assert_eq!(
                        chat_export::html(&md),
                        doc[if format == Format::Pdf {
                            "html"
                        } else {
                            "content"
                        }]
                        .as_str()
                        .unwrap()
                    );
                }
            }
        }
    }
    for (at, messages) in [
        json!([null]),
        json!([{"role":"assistant","steps":[null]}]),
        json!([{"role":"assistant","steps":[{"tool_calls":[{}]}]}]),
        json!([{"role":"assistant","steps":[{"tool_calls":true}]}]),
    ]
    .into_iter()
    .enumerate()
    {
        assert!(original["invalid"][at].as_bool().unwrap());
        assert!(chat_export::transcript(messages.as_array().unwrap(), "", &labels("en")).is_err());
    }
}

#[test]
fn native_flat_checkpoints_export_as_original_assistant_parts_without_mutating_metadata() {
    let messages = json!([{"role":"user","text":"Question","attachments":[{"image":true,"name":"private.png"}]},{"role":"assistant","content":"Read first","tool_calls":[{"function":{"name":"read_file","arguments":"{}"}}],"native":[{"signature":"keep"}]},{"role":"tool","content":"DO_NOT_EXPORT_RAW_TOOL"},{"role":"assistant","content":"Answer"},{"role":"compact","summary":"DO_NOT_EXPORT_SUMMARY","resume":true},{"role":"assistant","content":"Continued"}]);
    let before = messages.clone();
    let source = messages.as_array().unwrap();
    let adapted = chat_export::native_messages(source);
    assert_eq!(adapted.len(), 4);
    assert_eq!(adapted[1]["steps"][0]["native"][0]["signature"], "keep");
    let md = chat_export::transcript(&adapted, "", &labels("en")).unwrap();
    assert_eq!(
        md,
        "## You\n\nQuestion\n\n## Scoria\n\nRead first\n_→ read_file_\nAnswer\n\n_Earlier messages compacted_\n\n## Scoria\n\nContinued\n"
    );
    assert_eq!(
        chat_export::message_part(source, 1).unwrap(),
        chat_export::message_part(source, 3).unwrap()
    );
    assert_eq!(
        chat_export::message_part(source, 0).unwrap(),
        vec![source[0].clone()]
    );
    assert!(chat_export::message_part(source, usize::MAX).is_err());
    assert_eq!(messages, before);
}

#[test]
fn saved_unicode_documents_overwrite_atomically_and_reject_non_files_without_losing_prior_data() {
    let directory = PrivateProfile::new().unwrap();
    let file = directory.path().join("chosen.md");
    chat_export::save(&file, "Private 🦀火é\n".as_bytes()).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "Private 🦀火é\n");
    chat_export::save(&file, b"replacement").unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"replacement");
    let folder = directory.path().join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("keep"), b"untouched").unwrap();
    assert!(chat_export::save(&folder, b"not a file").is_err());
    assert_eq!(fs::read(folder.join("keep")).unwrap(), b"untouched");
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions.clone()).unwrap();
    assert!(chat_export::save(&file, b"must not override read-only").is_err());
    assert_eq!(fs::read(&file).unwrap(), b"replacement");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o600);
    }
    #[cfg(not(unix))]
    {
        permissions.set_readonly(false);
    }
    fs::set_permissions(&file, permissions).unwrap();
}

#[test]
fn native_owned_chrome_prints_a_static_safe_pdf_and_releases_its_private_profile() {
    use scoria::browser::{Browser, BrowserOptions};
    let profile = PrivateProfile::new().unwrap();
    let folder = profile.path().to_path_buf();
    let browser = Browser::launch(BrowserOptions {
        profile_dir: folder.join("chrome"),
        software_rendering: true,
        test_no_sandbox: std::env::var("SCORIA_BROWSER_TEST_NO_SANDBOX").as_deref() == Ok("1"),
        ..BrowserOptions::default()
    })
    .unwrap();
    let page = browser
        .create_tab("static-pdf-export", "about:blank")
        .unwrap();
    let html = chat_export::html(
        "# Original transcript\n\n## You\n\nLiteral <script>window.executed=true</script> & text.\n\n## Scoria\n\nNative printable answer.\n",
    );
    let pdf = browser.print_html_pdf(&page.id, &html).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.len() > 1000);
    assert_eq!(
        browser
            .evaluate(&page.id, "typeof window.executed")
            .unwrap(),
        "undefined"
    );
    let mut reader = Command::new("pdftotext")
        .args(["-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    reader.stdin.take().unwrap().write_all(&pdf).unwrap();
    let text = reader.wait_with_output().unwrap();
    assert!(text.status.success());
    let text = String::from_utf8(text.stdout).unwrap();
    assert!(text.contains("Original transcript"));
    assert!(text.contains("Native printable answer."));
    assert!(browser.print_html_pdf("unknown-tab", &html).is_err());
    browser.shutdown().unwrap();
    drop(browser);
    drop(profile);
    assert!(!folder.exists());
}

#[test]
fn app_shutdown_stops_only_owned_browsers_while_devtools_is_busy_and_blocks_late_launches() {
    use scoria::browser::{Browser, BrowserOptions};
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    };
    const TEST: &str =
        "app_shutdown_stops_only_owned_browsers_while_devtools_is_busy_and_blocks_late_launches";
    if std::env::var("SCORIA_EXPORT_OTHER_PROCESS").as_deref() == Ok("1") {
        thread::sleep(Duration::from_secs(30));
        return;
    }
    if std::env::var("SCORIA_EXPORT_SHUTDOWN_HELPER").as_deref() != Ok("1") {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env("SCORIA_EXPORT_SHUTDOWN_HELPER", "1")
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    }
    struct Other(std::process::Child);
    impl Drop for Other {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut other = Other(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST])
            .env("SCORIA_EXPORT_OTHER_PROCESS", "1")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let (entered, ready) = mpsc::channel();
    let server = thread::spawn(move || {
        while !stopped.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut socket, _)) => {
                    socket
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .unwrap();
                    let mut data = [0; 4096];
                    let len = socket.read(&mut data).unwrap_or(0);
                    if String::from_utf8_lossy(&data[..len]).contains("GET /entered ") {
                        let _ = entered.send(());
                    }
                    let body = "<!doctype html><title>Owned shutdown fixture</title>";
                    let _ = write!(
                        socket,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(_) => break,
            }
        }
    });
    let profile1 = PrivateProfile::new().unwrap();
    let profile2 = PrivateProfile::new().unwrap();
    let profile3 = PrivateProfile::new().unwrap();
    let options = |profile: &PrivateProfile| BrowserOptions {
        profile_dir: profile.path().join("chrome"),
        software_rendering: true,
        test_no_sandbox: std::env::var("SCORIA_BROWSER_TEST_NO_SANDBOX").as_deref() == Ok("1"),
        ..BrowserOptions::default()
    };
    let browser1 = Arc::new(Browser::launch(options(&profile1)).unwrap());
    let browser2 = Browser::launch(options(&profile2)).unwrap();
    let page = browser1.create_tab("busy-shutdown", &address).unwrap();
    browser2.create_tab("idle-shutdown", "about:blank").unwrap();
    let held = browser1.clone();
    let blocked = thread::spawn(move || {
        held.evaluate(&page.id, "fetch('/entered').then(()=>new Promise(()=>{}))")
    });
    ready
        .recv_timeout(Duration::from_secs(5))
        .expect("Chrome entered a DevTools evaluation that holds its protocol lock");
    let shutdown = scoria::browser::prepare_shutdown();
    assert!(Browser::launch(options(&profile3)).is_err());
    let began = Instant::now();
    shutdown.finish();
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "Shutdown waited for the15sDevTools deadline"
    );
    assert!(blocked.join().unwrap().is_err());
    assert_eq!(browser1.pid().unwrap(), None);
    assert_eq!(browser2.pid().unwrap(), None);
    assert!(
        other.0.try_wait().unwrap().is_none(),
        "An unrelated owned test process must not be included in the Chrome registry"
    );
    drop(browser1);
    drop(browser2);
    stop.store(true, Ordering::Release);
    server.join().unwrap();
}
