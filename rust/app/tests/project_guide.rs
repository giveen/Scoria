use scoria::project_guide;
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("scoria-project-guide-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("workspace")).unwrap();
        fs::create_dir_all(root.join("profile/store")).unwrap();
        Self(root)
    }
    fn compare(&self) -> Value {
        let cwd = self.0.join("workspace");
        let profile = self.0.join("profile");
        let guide = project_guide::load(&cwd, &profile.join("store"));
        let native = json!({"prompt":guide.as_ref().map(|guide|guide.prompt()),"guide":guide});
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let result = Command::new("node")
            .arg(source.join("rust/app/tests/support/project_guide.cjs"))
            .arg(&source)
            .arg(cwd)
            .arg(profile)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let original: Value = serde_json::from_slice(&result.stdout).unwrap();
        assert_eq!(native, original);
        native
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn actual_source_names_decoding_limits_and_prompt_are_preserved() {
    let cases = [
        (
            "AGENTS.md",
            b" \xef\xbb\xbfRun tests\r\nThen build \r\n".to_vec(),
        ),
        (
            "aGeNtS.Md",
            "\u{85}kept\u{85}\r\n\u{feff} ".as_bytes().to_vec(),
        ),
        ("agent.md", b"fallback file".to_vec()),
        ("agents.md", Vec::new()),
        ("agents.md", vec![b'a'; 32 * 1024]),
        ("agents.md", vec![b'a'; 32 * 1024 + 1]),
        (
            "agents.md",
            [vec![b'a'; 32 * 1024 - 1], "🦀".as_bytes().to_vec()].concat(),
        ),
        (
            "agents.md",
            [
                vec![b'a'; 32 * 1024 - 3],
                "\u{fffd}tail".as_bytes().to_vec(),
            ]
            .concat(),
        ),
        ("agents.md", vec![0xff, 0xff, b'a', 0x80]),
    ];
    for (name, content) in cases {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("workspace").join(name), content).unwrap();
        fixture.compare();
    }
    let fixture = Fixture::new();
    fs::write(fixture.0.join("workspace/AGENT.md"), "fallback").unwrap();
    fs::write(fixture.0.join("workspace/AGENTS.MD"), "preferred").unwrap();
    assert_eq!(fixture.compare()["guide"]["text"], "preferred");
}

#[test]
fn absent_directory_and_private_aliases_are_unavailable() {
    let fixture = Fixture::new();
    assert!(fixture.compare()["guide"].is_null());
    fs::create_dir(fixture.0.join("workspace/AGENTS.md")).unwrap();
    assert!(fixture.compare()["guide"].is_null());
    fs::remove_dir(fixture.0.join("workspace/AGENTS.md")).unwrap();
    assert!(project_guide::load(std::path::Path::new("relative"), &fixture.0).is_none());
    #[cfg(unix)]
    {
        fs::write(fixture.0.join("profile/store/secret.md"), "private secret").unwrap();
        std::os::unix::fs::symlink(
            fixture.0.join("profile/store/secret.md"),
            fixture.0.join("workspace/AGENTS.md"),
        )
        .unwrap();
        assert!(fixture.compare()["guide"].is_null());
    }
}
