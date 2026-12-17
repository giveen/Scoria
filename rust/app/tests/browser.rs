use scoria::browser::{Browser, BrowserOptions};
use serde_json::Value;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

struct Fixture {
    root: PathBuf,
    address: String,
    stop: Arc<AtomicBool>,
    server: Option<thread::JoinHandle<()>>,
}
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-browser-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let server = thread::spawn(move || {
            while !stopped.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut socket, _)) => {
                        socket
                            .set_read_timeout(Some(Duration::from_secs(2)))
                            .unwrap();
                        let mut request = Vec::new();
                        let mut buffer = [0; 4096];
                        loop {
                            match socket.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(n) => {
                                    request.extend_from_slice(&buffer[..n]);
                                    if request.windows(4).any(|part| part == b"\r\n\r\n") {
                                        break;
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let request = String::from_utf8_lossy(&request);
                        let route = request
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        let (status,content_type,body)=match route {
                "/download" if request.to_lowercase().contains("fixture_session=owned-cookie")=>("200 OK","application/octet-stream",b"owned browser download \xf0\x9f\xa6\x86".to_vec()),
                "/download"=>("403 Forbidden","text/plain",b"cookie missing".to_vec()),
                "/two"=>("200 OK","text/html",b"<!doctype html><title>Second fixture</title><h1>Second page</h1><a href='/one'>Return</a>".to_vec()),
                _=>("200 OK","text/html",br#"<!doctype html><html><head><meta charset="UTF-8"><title>Scoria browser fixture</title><style>body{font:20px sans-serif;background:#151a1f;color:#eff2f5;margin:30px;height:2400px}button,input,select{font:inherit;margin:10px;padding:10px}button{background:#f2662b;color:#fff}</style></head><body><h1>Native browser fixture</h1><label>Name <input id="name" aria-label="Name"></label><button id="increment" onclick="this.textContent='Clicked '+(++window.count)">Click me</button><select id="choice" aria-label="Choice"><option value="a">Alpha</option><option value="b">Beta</option></select><input id="upload" type="file" multiple><input type="password" value="never-return-password"><a href="/two">Next page</a><script>window.count=0</script></body></html>"#.to_vec()),
            };
                        let headers = format!(
                            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = socket.write_all(headers.as_bytes());
                        let _ = socket.write_all(&body);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5))
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            root,
            address,
            stop,
            server: Some(server),
        }
    }
    fn options(&self) -> BrowserOptions {
        BrowserOptions {
            profile_dir: self.root.join("profile"),
            software_rendering: true,
            test_no_sandbox: std::env::var("SCORIA_BROWSER_TEST_NO_SANDBOX").as_deref() == Ok("1"),
            ..BrowserOptions::default()
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn reference<'a>(read: &'a Value, label: &str) -> &'a str {
    read["elements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|element| element["label"] == label)
        .unwrap()["ref"]
        .as_str()
        .unwrap()
}

#[test]
fn standard_sandbox_launch() {
    let fixture = Fixture::new();
    let mut options = fixture.options();
    options.test_no_sandbox = false;
    assert!(!BrowserOptions::default().test_no_sandbox);
    let browser = Browser::launch(options).unwrap();
    let tab = browser
        .create_tab("sandbox-probe", &format!("{}/one", fixture.address))
        .unwrap();
    assert_eq!(tab.title, "Scoria browser fixture");
    browser.shutdown().unwrap();
}

#[test]
fn real_chrome_tabs_navigation_input_refs_and_png_viewport() {
    let fixture = Fixture::new();
    let browser = Browser::launch(fixture.options()).unwrap();
    let tab = browser
        .create_tab("chat-a", &format!("{}/one", fixture.address))
        .unwrap();
    assert_eq!(tab.title, "Scoria browser fixture");
    assert_eq!(browser.tabs("chat-a").unwrap().len(), 1);
    assert!(browser.tabs("chat-b").unwrap().is_empty());
    let read = browser.read(&tab.id).unwrap();
    assert!(
        read["text"]
            .as_str()
            .unwrap()
            .contains("Native browser fixture")
    );
    assert!(!read.to_string().contains("never-return-password"));
    browser
        .fill_ref(&tab.id, reference(&read, "Name"), "火山 🦆")
        .unwrap();
    assert_eq!(
        browser
            .evaluate(&tab.id, "document.querySelector('#name').value")
            .unwrap(),
        "火山 🦆"
    );
    browser
        .click_ref(&tab.id, reference(&read, "Click me"))
        .unwrap();
    assert_eq!(
        browser
            .evaluate(&tab.id, "document.querySelector('#increment').textContent")
            .unwrap(),
        "Clicked 1"
    );
    browser
        .select_ref(&tab.id, reference(&read, "Choice"), "b")
        .unwrap();
    assert_eq!(
        browser
            .evaluate(&tab.id, "document.querySelector('#choice').value")
            .unwrap(),
        "b"
    );
    browser
        .evaluate(
            &tab.id,
            "document.querySelector('#name').focus();document.querySelector('#name').select();true",
        )
        .unwrap();
    browser.insert_text(&tab.id, "native typing").unwrap();
    browser.key(&tab.id, "Backspace", 0).unwrap();
    assert_eq!(
        browser
            .evaluate(&tab.id, "document.querySelector('#name').value")
            .unwrap(),
        "native typin"
    );
    let geometry=browser.evaluate(&tab.id,"(()=>{const r=document.querySelector('#increment').getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2}})()").unwrap();
    browser
        .click(
            &tab.id,
            geometry["x"].as_f64().unwrap(),
            geometry["y"].as_f64().unwrap(),
        )
        .unwrap();
    assert_eq!(browser.evaluate(&tab.id, "window.count").unwrap(), 2);
    browser
        .evaluate(&tab.id, "document.querySelector('#name').focus();true")
        .unwrap();
    browser.key(&tab.id, "a", 2).unwrap();
    browser
        .insert_text(&tab.id, "Selected replacement")
        .unwrap();
    assert_eq!(
        browser
            .evaluate(&tab.id, "document.querySelector('#name').value")
            .unwrap(),
        "Selected replacement"
    );
    let png = browser.screenshot(&tab.id).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 1280);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 720);
    assert!(png.len() > 5000);
    browser.resize(&tab.id, 900, 600).unwrap();
    let png = browser.screenshot(&tab.id).unwrap();
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 900);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 600);
    let second = browser
        .navigate(&tab.id, &format!("{}/two", fixture.address))
        .unwrap();
    assert_eq!(second.title, "Second fixture");
    assert!(second.can_go_back);
    assert_eq!(
        browser.back(&tab.id).unwrap().title,
        "Scoria browser fixture"
    );
    assert!(browser.info(&tab.id).unwrap().can_go_forward);
    assert_eq!(browser.forward(&tab.id).unwrap().title, "Second fixture");
    assert_eq!(browser.reload(&tab.id).unwrap().title, "Second fixture");
    assert!(
        browser
            .fill_ref(&tab.id, reference(&read, "Name"), "stale")
            .is_err()
    );
    let other = browser
        .create_tab("chat-b", &format!("{}/one", fixture.address))
        .unwrap();
    assert_eq!(browser.tabs("chat-a").unwrap().len(), 1);
    assert_eq!(browser.tabs("chat-b").unwrap()[0].id, other.id);
    browser.close_tab(&other.id).unwrap();
    assert!(browser.tabs("chat-b").unwrap().is_empty());
    assert!(browser.navigate(&tab.id, "file:///etc/passwd").is_err());
    assert!(browser.navigate(&tab.id, "javascript:alert(1)").is_err());
    assert!(browser.resize(&tab.id, 0, 1).is_err());
    let pid = browser.pid().unwrap().unwrap();
    browser.shutdown().unwrap();
    #[cfg(target_os = "linux")]
    assert!(!PathBuf::from(format!("/proc/{pid}")).exists());
}

#[test]
fn real_chrome_upload_download_and_private_profile_boundaries() {
    let fixture = Fixture::new();
    let browser = Browser::launch(fixture.options()).unwrap();
    let tab = browser
        .create_tab("files", &format!("{}/one", fixture.address))
        .unwrap();
    let workspace = fixture.root.join("workspace");
    fs::create_dir_all(&workspace).unwrap();
    let file = workspace.join("hello.txt");
    fs::write(&file, "upload fixture").unwrap();
    let private = fixture.root.join("profile");
    browser
        .upload_files(
            &tab.id,
            "#upload",
            std::slice::from_ref(&file),
            &workspace,
            &private,
        )
        .unwrap();
    assert_eq!(
        browser
            .evaluate(&tab.id, "document.querySelector('#upload').files[0].name")
            .unwrap(),
        "hello.txt"
    );
    assert!(
        browser
            .upload_files(
                &tab.id,
                "#upload",
                &[private.join(".scoria-managed-browser")],
                &workspace,
                &private
            )
            .is_err()
    );
    browser
        .evaluate(
            &tab.id,
            "document.cookie='fixture_session=owned-cookie;path=/';true",
        )
        .unwrap();
    let destination = workspace.join("saved.bin");
    browser
        .download(
            &tab.id,
            &format!("{}/download", fixture.address),
            &destination,
            &workspace,
            &private,
        )
        .unwrap();
    assert_eq!(
        fs::read(&destination).unwrap(),
        "owned browser download 🦆".as_bytes()
    );
    assert!(
        browser
            .download(
                &tab.id,
                &format!("{}/download", fixture.address),
                &private.join("secret"),
                &workspace,
                &private
            )
            .is_err()
    );
    assert!(
        browser
            .download(
                &tab.id,
                "http://127.0.0.1:1/download",
                &workspace.join("other"),
                &workspace,
                &private
            )
            .is_err()
    );
    browser.shutdown().unwrap();
}

#[test]
fn owned_profile_persists_site_state_and_never_attaches_another_profile() {
    let fixture = Fixture::new();
    let options = fixture.options();
    let browser = Browser::launch(options.clone()).unwrap();
    let tab = browser
        .create_tab("persist", &format!("{}/one", fixture.address))
        .unwrap();
    browser
        .evaluate(
            &tab.id,
            "localStorage.setItem('scoria-fixture','persistent');true",
        )
        .unwrap();
    assert!(
        Browser::launch(options.clone()).is_err(),
        "A live owned profile must not be attached a second time"
    );
    browser.shutdown().unwrap();
    let browser = Browser::launch(options).unwrap();
    let tab = browser
        .create_tab("persist", &format!("{}/one", fixture.address))
        .unwrap();
    assert_eq!(
        browser
            .evaluate(&tab.id, "localStorage.getItem('scoria-fixture')")
            .unwrap(),
        "persistent"
    );
    browser.shutdown().unwrap();
    let unrelated = fixture.root.join("unrelated-profile");
    fs::create_dir_all(&unrelated).unwrap();
    fs::write(unrelated.join("Preferences"), "user data").unwrap();
    let mut options = fixture.options();
    options.profile_dir = unrelated.clone();
    assert!(Browser::launch(options).is_err());
    assert_eq!(
        fs::read_to_string(unrelated.join("Preferences")).unwrap(),
        "user data"
    );
}
