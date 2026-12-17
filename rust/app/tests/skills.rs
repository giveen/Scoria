use scoria::skills::{self, Skills};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    thread,
};

struct Fixture {
    root: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-skills-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }
    fn service(&self) -> Skills {
        Skills::new(
            self.root.join("home"),
            self.root.join("chats"),
            vec![self.root.join("private")],
        )
    }
    fn skill(&self, path: &str, name: &str, description: &str) {
        let dir = self.root.join(path);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("SKILL.md"),
            format!(
                "---\nname: {name}\ndescription: {description}\n---\nInstructions for {name}.\n"
            ),
        )
        .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn files(body: &str) -> BTreeMap<String, Vec<u8>> {
    BTreeMap::from([
        (
            "SKILL.md".into(),
            format!(
                "---\nname: native-fixture\ndescription: A verified native fixture\n---\n{body}"
            )
            .into_bytes(),
        ),
        ("scripts/check.py".into(), b"print('fixture')".to_vec()),
    ])
}

#[test]
fn frontmatter_matches_the_actual_original_parser_and_handles_unicode_indent() {
    let f = Fixture::new();
    let script = f.root.join("reference.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm');const source=fs.readFileSync(process.argv[2],'utf8');const start=source.indexOf('function frontmatter('),end=source.indexOf('// What is kept of a skill',start);let input='';process.stdin.on('data',part=>input+=part);process.stdin.on('end',()=>process.stdout.write(JSON.stringify(vm.runInNewContext(source.slice(start,end)+'\nfrontmatter(input)',{input:JSON.parse(input)}))));"#).unwrap();
    let reference = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../desktop/skills.js");
    for source in [
        "\u{feff}---\r\nname: 'one''two'\r\ndescription: Use when: a colon follows\r\nmetadata:\r\n  version: \"1\"\r\n---\r\nRead this",
        "---\nname: folded\ndescription: >\n  First line\n  second line\n\n  a paragraph\ncompatibility: |\n  Python\n    preserve this indent\n---\nBody",
        "---\nname: \"火山\"\ndescription: A skill\n---\nContent",
    ] {
        let mut child = Command::new("node")
            .arg(&script)
            .arg(&reference)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(serde_json::to_string(source).unwrap().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
        let (head, body) = skills::frontmatter(source).unwrap();
        assert_eq!(json!({"head":head,"body":body}), expected);
    }
    assert!(skills::frontmatter("No frontmatter").is_none());
    assert!(
        skills::frontmatter(
            "---\ndescription: |\n\u{2003}Unicode whitespace\n  two spaces\n---\nBody"
        )
        .is_some()
    );
}

#[test]
fn discovery_uses_project_precedence_and_excludes_projectless_and_private_roots() {
    let f = Fixture::new();
    f.skill("home/.agents/skills/shared", "shared", "User version");
    f.skill(
        "home/.claude/skills/claude",
        "claude-only",
        "Claude version",
    );
    f.skill("project/.agents/skills/shared", "shared", "Project version");
    f.skill(
        "chats/chat/.agents/skills/unsafe",
        "unsafe-chat",
        "Must not be a project skill",
    );
    f.skill(
        "private/.agents/skills/private",
        "private-skill",
        "Must stay private",
    );
    let service = f.service();
    let own = service.list(None).unwrap();
    assert_eq!(own.len(), 2);
    let project = service.list(Some(&f.root.join("project"))).unwrap();
    let shared = project.iter().find(|s| s.name == "shared").unwrap();
    assert_eq!(shared.from, "project");
    assert_eq!(shared.description, "Project version");
    assert!(
        !service
            .list(Some(&f.root.join("chats/chat")))
            .unwrap()
            .iter()
            .any(|s| s.name == "unsafe-chat")
    );
    assert!(
        !service
            .list(Some(&f.root.join("private")))
            .unwrap()
            .iter()
            .any(|s| s.name == "private-skill")
    );
    let dir = f.root.join("home/.agents/skills/shared");
    fs::create_dir_all(dir.join("scripts")).unwrap();
    fs::write(dir.join("scripts/check.py"), "fixture").unwrap();
    let doc = service.read("shared", None).unwrap().unwrap();
    assert!(doc.skill.scripts);
    assert_eq!(doc.files, ["scripts/check.py"]);
    assert!(doc.body.contains("Instructions for shared"));
}

#[test]
fn reviewed_install_is_invisible_until_commit_and_discard_or_drop_removes_staging() {
    let f = Fixture::new();
    let service = f.service();
    let prepared = service
        .stage(
            files("Reviewed instructions"),
            "fallback",
            "https://example.test/skill",
        )
        .unwrap();
    assert!(service.list(None).unwrap().is_empty());
    assert_eq!(prepared.skill["scripts"][0], "scripts/check.py");
    let installed = service.commit(&prepared.token).unwrap();
    assert_eq!(installed.name, "native-fixture");
    assert_eq!(installed.source, "https://example.test/skill");
    assert_eq!(service.list(None).unwrap().len(), 1);
    assert!(service.commit(&prepared.token).is_err());
    let update = service
        .stage(
            files("Updated instructions"),
            "fallback",
            "https://example.test/update",
        )
        .unwrap();
    assert_eq!(update.skill["updated"], true);
    service.discard(&update.token).unwrap();
    assert!(
        service
            .read("native-fixture", None)
            .unwrap()
            .unwrap()
            .body
            .contains("Reviewed instructions")
    );
    let abandoned = service
        .stage(files("Abandoned"), "fallback", "source")
        .unwrap();
    let dir = service.installed();
    assert!(fs::read_dir(&dir).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .contains(&abandoned.token)
    }));
    drop(service);
    assert!(!fs::read_dir(dir).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .contains(&abandoned.token)
    }));
}

#[test]
fn installation_preserves_user_owned_skills_and_restores_managed_skill_on_failed_swap() {
    let f = Fixture::new();
    let service = f.service();
    f.skill(
        "home/.agents/skills/native-fixture",
        "native-fixture",
        "User owned",
    );
    assert!(
        service
            .stage(files("Replacement"), "fallback", "source")
            .is_err()
    );
    assert!(
        service
            .read("native-fixture", None)
            .unwrap()
            .unwrap()
            .skill
            .description
            .contains("User owned")
    );
    fs::remove_dir_all(service.installed().join("native-fixture")).unwrap();
    let first = service
        .stage(files("Old body"), "fallback", "first")
        .unwrap();
    service.commit(&first.token).unwrap();
    let second = service
        .stage(files("New body"), "fallback", "second")
        .unwrap();
    let fresh = fs::read_dir(service.installed())
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .contains(&second.token)
        })
        .unwrap();
    fs::remove_dir_all(fresh).unwrap();
    assert!(service.commit(&second.token).is_err());
    assert_eq!(
        service.read("native-fixture", None).unwrap().unwrap().body,
        "Old body"
    );
    assert!(
        service
            .stage(
                BTreeMap::from([("../outside".into(), b"escape".to_vec())]),
                "fallback",
                "source"
            )
            .is_err()
    );
    assert!(!f.root.join("outside").exists());
    let mut aliases = files("Aliases");
    aliases.insert("scripts\\check.py".into(), b"different".to_vec());
    assert!(service.stage(aliases, "fallback", "source").is_err());
}

fn archive(name: &str, body: &[u8], method: u16, mode: u32) -> Vec<u8> {
    let data = if method == 8 {
        let mut writer =
            flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        writer.write_all(body).unwrap();
        writer.finish().unwrap()
    } else {
        body.to_vec()
    };
    let crc = crc32fast::hash(body);
    let packed = data.len() as u32;
    let mut out = Vec::new();
    out.extend(0x04034b50u32.to_le_bytes());
    for n in [20u16, 0, method, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    for n in [crc, packed, body.len() as u32] {
        out.extend(n.to_le_bytes());
    }
    out.extend((name.len() as u16).to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out.extend(name.as_bytes());
    out.extend(data);
    let offset = out.len() as u32;
    out.extend(0x02014b50u32.to_le_bytes());
    for n in [20u16, 20, 0, method, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    for n in [crc, packed, body.len() as u32] {
        out.extend(n.to_le_bytes());
    }
    for n in [name.len() as u16, 0, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    out.extend(mode.to_le_bytes());
    out.extend(0u32.to_le_bytes());
    out.extend(name.as_bytes());
    let directory = out.len() as u32 - offset;
    out.extend(0x06054b50u32.to_le_bytes());
    for n in [0u16, 0, 1, 1] {
        out.extend(n.to_le_bytes());
    }
    out.extend(directory.to_le_bytes());
    out.extend(offset.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

#[test]
fn stored_and_deflated_zip_are_checked_before_writes_and_malformed_input_never_panics() {
    for method in [0, 8] {
        let bytes = archive("fixture/SKILL.md", b"archive fixture", method, 0);
        let entries = skills::unzip(&bytes).unwrap();
        assert_eq!(entries["fixture/SKILL.md"], b"archive fixture");
        let selected = skills::select_archive(entries, "fallback", "").unwrap();
        assert_eq!(selected.1, "fixture");
        assert!(selected.0.contains_key("SKILL.md"));
        for len in (0..bytes.len()).step_by(3) {
            assert!(skills::unzip(&bytes[..len]).is_err());
        }
    }
    assert!(skills::unzip(&archive("../SKILL.md", b"escape", 0, 0)).is_err());
    assert!(skills::unzip(&archive("SKILL.md", b"target", 0, 0xa0000000)).is_err());
    let mut corrupt = archive("SKILL.md", b"checksum", 0, 0);
    corrupt[38] ^= 1;
    assert!(skills::unzip(&corrupt).is_err());
    let bomb = archive("SKILL.md", &vec![b'x'; 12 * 1024 * 1024 + 1], 8, 0);
    assert!(skills::unzip(&bomb).is_err());
    let choices = skills::select_archive(
        BTreeMap::from([("a/SKILL.md".into(), vec![]), ("b/SKILL.md".into(), vec![])]),
        "fallback",
        "",
    )
    .unwrap_err();
    assert_eq!(
        choices.downcast_ref::<skills::Choices>().unwrap().choices,
        ["a", "b"]
    );
}

#[test]
fn real_http_preparation_downloads_then_waits_for_review() {
    let f = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/SKILL.md", listener.local_addr().unwrap());
    let peer = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut buffer = [0; 4096];
        socket
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        let mut request = Vec::new();
        while !request.windows(4).any(|part| part == b"\r\n\r\n") {
            let n = socket.read(&mut buffer).unwrap();
            assert_ne!(n, 0);
            request.extend_from_slice(&buffer[..n]);
        }
        let body = "---\nname: downloaded\ndescription: A real loopback download\n---\nDownload instructions";
        write!(
            socket,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    let service = f.service();
    let ready = service.prepare(&url, "").unwrap();
    peer.join().unwrap();
    assert!(service.list(None).unwrap().is_empty());
    assert_eq!(service.commit(&ready.token).unwrap().name, "downloaded");
    assert!(service.prepare("file:///etc/passwd", "").is_err());
    assert!(
        service
            .prepare("http://user:password@example.test/skill", "")
            .is_err()
    );
}

#[test]
fn explicit_mentions_and_skill_resources_reach_both_native_provider_formats() {
    let f = Fixture::new();
    let service = f.service();
    let ready = service
        .stage(files("NATIVE_SKILL_ACTIVE"), "fallback", "source")
        .unwrap();
    service.commit(&ready.token).unwrap();
    let available = service.list(None).unwrap();
    assert_eq!(
        skills::mentions(
            "Use /native-fixture, (/native-fixture) but https://host/native-fixture and /native-fixture/path stay plain.",
            &available
        ),
        ["native-fixture"]
    );
    let mut messages = vec![
        json!({"role":"user","text":"Use /native-fixture","content":"Use /native-fixture","attachments":[{"name":"image.png","payload":{"type":"image","url":"data:image/png;base64,aGVsbG8="}},{"name":"document.txt","payload":{"type":"text","text":"ATTACHED_TEXT"}}]}),
    ];
    let mut system = String::new();
    assert!(
        service
            .prepare_turn(&mut messages, &mut system, None, true)
            .unwrap()
    );
    assert!(system.contains("native-fixture: A verified native fixture"));
    assert!(
        messages[0]["nativeSkillInstructions"]
            .as_str()
            .unwrap()
            .contains("NATIVE_SKILL_ACTIVE")
    );
    let responses = scoria::responses::convert_messages(&messages, "", true).unwrap();
    let anthropic = scoria::anthropic::convert_messages(&messages, "", true, false).unwrap();
    for wire in [&responses, &anthropic] {
        let wire = wire.to_string();
        assert!(wire.contains("NATIVE_SKILL_ACTIVE"));
        assert!(wire.contains("ATTACHED_TEXT"));
        assert!(!wire.contains("nativeSkillInstructions"));
    }
    assert!(responses.to_string().contains("input_image"));
    assert!(anthropic.to_string().contains("base64"));
    assert_eq!(
        service
            .read_resource("native-fixture", "scripts/check.py", None)
            .unwrap(),
        "print('fixture')"
    );
    assert!(
        service
            .read_resource("native-fixture", "../outside", None)
            .is_err()
    );
    #[cfg(unix)]
    {
        let private = f.root.join("private");
        fs::create_dir_all(&private).unwrap();
        fs::write(private.join("secret"), "PRIVATE").unwrap();
        std::os::unix::fs::symlink(
            private.join("secret"),
            service.installed().join("native-fixture/escape"),
        )
        .unwrap();
        assert!(
            service
                .read_resource("native-fixture", "escape", None)
                .is_err()
        );
    }
    let before = messages[0]["nativeSkillInstructions"].clone();
    fs::write(
        service.installed().join("native-fixture/SKILL.md"),
        "---\nname: native-fixture\ndescription: Changed\n---\nNew instructions",
    )
    .unwrap();
    assert!(
        !service
            .prepare_turn(&mut messages, &mut String::new(), None, true)
            .unwrap()
    );
    assert_eq!(messages[0]["nativeSkillInstructions"], before);
}
