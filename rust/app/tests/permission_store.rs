use scoria::{crypto::SecretKey, permissions::store::Grants, store::Store};
use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

struct Fixture(PathBuf, Store);
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-grants-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.join("store"));
        store
            .write("index", &json!({"chats":[{"id":"first"},{"id":"second"}]}))
            .unwrap();
        Self(root, store)
    }
    fn grants(&self, id: &str) -> Grants {
        Grants::new(self.1.clone(), id.into(), None)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn grants_persist_per_chat_and_reset_is_observed_across_owners() {
    let fixture = Fixture::new();
    let first = fixture.grants("first");
    let peer = fixture.grants("first");
    let second = fixture.grants("second");
    let cancel = AtomicBool::new(false);
    first.allow("exact-command", &cancel).unwrap();
    assert!(peer.contains("exact-command"));
    assert!(!second.contains("exact-command"));
    assert_eq!(
        fixture.1.read("permissions/first").unwrap().unwrap(),
        json!({"version":1,"rules":["exact-command"]})
    );
    // A fresh owner reads persisted state rather than a shared in-memory allowlist.
    assert!(fixture.grants("first").contains("exact-command"));
    peer.reset().unwrap();
    assert!(!first.contains("exact-command"));
    assert!(fixture.1.read("permissions/first").unwrap().is_none());
}
#[test]
fn protected_grants_have_the_original_sealed_format_and_revocation_drops_access() {
    let fixture = Fixture::new();
    fixture
        .1
        .write(
            "index",
            &json!({"chats":[{"id":"first","lock":{"salt":"fixture"}}]}),
        )
        .unwrap();
    let key = SecretKey::random();
    let grants = Grants::new(fixture.1.clone(), "first".into(), Some(key.clone()));
    grants
        .allow("PRIVATE_PERMISSION_FIXTURE", &AtomicBool::new(false))
        .unwrap();
    let saved = fixture.1.read("permissions/first").unwrap().unwrap();
    assert_eq!(saved["version"], 1);
    assert!(!saved.to_string().contains("PRIVATE_PERMISSION_FIXTURE"));
    let body = key
        .open(&serde_json::from_value(saved["sealed"].clone()).unwrap())
        .unwrap();
    assert_eq!(body, json!({"rules":["PRIVATE_PERMISSION_FIXTURE"]}));
    assert!(
        !fixture
            .grants("first")
            .contains("PRIVATE_PERMISSION_FIXTURE")
    );
    let wrong = Grants::new(fixture.1.clone(), "first".into(), Some(SecretKey::random()));
    assert!(!wrong.contains("PRIVATE_PERMISSION_FIXTURE"));
    let worker = grants.clone();
    grants.revoke();
    assert!(!worker.contains("PRIVATE_PERMISSION_FIXTURE"));
    assert!(worker.allow("new", &AtomicBool::new(false)).is_err());
    assert!(worker.reset().is_err());
    assert_eq!(fixture.1.read("permissions/first").unwrap().unwrap(), saved);
}
#[test]
fn malformed_locked_deleted_or_failed_storage_never_grants_and_reset_recovers_bad_json() {
    let fixture = Fixture::new();
    let grants = fixture.grants("first");
    fs::create_dir_all(fixture.0.join("store/permissions")).unwrap();
    fs::write(fixture.0.join("store/permissions/first.json"), b"broken").unwrap();
    assert!(!grants.contains("anything"));
    assert!(grants.allow("anything", &AtomicBool::new(false)).is_err());
    grants.reset().unwrap();
    // A directory at the destination makes the final atomic rename fail.
    fs::create_dir(fixture.0.join("store/permissions/first.json")).unwrap();
    assert!(grants.allow("anything", &AtomicBool::new(false)).is_err());
    assert!(!grants.contains("anything"));
    fs::remove_dir(fixture.0.join("store/permissions/first.json")).unwrap();
    // Fail the final rename only after the old rules were read successfully.
    let error = grants
        .allow_unless("commit-failure", || {
            fs::create_dir(fixture.0.join("store/permissions/first.json")).unwrap();
            false
        })
        .unwrap_err();
    assert!(error.to_string().contains("Write store key"), "{error:#}");
    assert!(!grants.contains("commit-failure"));
    fs::remove_dir(fixture.0.join("store/permissions/first.json")).unwrap();
    fixture.1.write("index", &json!({"chats":[]})).unwrap();
    assert!(grants.allow("anything", &AtomicBool::new(false)).is_err());
    assert!(!grants.contains("anything"));
}
#[test]
fn cancellation_is_checked_before_commit_and_concurrent_saves_do_not_lose_rules() {
    let fixture = Fixture::new();
    let grants = fixture.grants("first");
    let cancel = Arc::new(AtomicBool::new(true));
    assert!(grants.allow("cancelled", &cancel).is_err());
    assert!(fixture.1.read("permissions/first").unwrap().is_none());
    cancel.store(false, Ordering::Release);
    std::thread::scope(|scope| {
        for n in 0..16 {
            let grants = fixture.grants("first");
            let cancel = cancel.clone();
            scope.spawn(move || grants.allow(&format!("rule-{n}"), &cancel).unwrap());
        }
    });
    assert_eq!(grants.rules().unwrap().len(), 16);
    assert!(!grants.contains("cancelled"));
}
#[test]
fn source_limits_deduplicate_filter_and_count_utf16_units() {
    let fixture = Fixture::new();
    let grants = fixture.grants("first");
    fixture
        .1
        .write(
            "permissions/first",
            &json!({"rules":[null,1,"same","same","","😀".repeat(8000),"😀".repeat(8001)]}),
        )
        .unwrap();
    assert_eq!(
        grants.rules().unwrap(),
        vec!["same".to_owned(), String::new(), "😀".repeat(8000)]
    );
    assert!(
        grants
            .allow(&"😀".repeat(8001), &AtomicBool::new(false))
            .is_err()
    );
    assert!(grants.allow("", &AtomicBool::new(false)).is_err());
    let keys = (0..140).map(|n| format!("rule-{n}")).collect::<Vec<_>>();
    fixture
        .1
        .write("permissions/first", &json!({"rules":keys}))
        .unwrap();
    assert_eq!(grants.rules().unwrap().len(), 128);
    assert!(grants.allow("overflow", &AtomicBool::new(false)).is_err());
    grants.allow("rule-127", &AtomicBool::new(false)).unwrap();
    assert_eq!(grants.rules().unwrap().len(), 128);
}

#[test]
fn unchanged_original_library_permissions_and_webcrypto_interoperate() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let key = SecretKey::random();
    let native =
        json!({"version":1,"sealed":key.seal(&json!({"rules":["NATIVE_GRANT"]})).unwrap()});
    let mut cases = Vec::new();
    for operation in ["read", "allow", "reset"] {
        for (protected, locked, gone, cancelled, failure) in [
            (false, false, false, false, false),
            (true, false, false, false, false),
            (true, true, false, false, false),
            (false, false, true, false, false),
            (false, false, false, true, false),
            (false, false, false, false, true),
        ] {
            for before in [
                json!(null),
                json!({"rules":["old","old",null,4,"", "😀".repeat(8001)]}),
            ] {
                cases.push(json!({"operation":operation,"protected":protected,"locked":locked,"gone":gone,"cancelled":cancelled,"failure":failure,"before":before,"rule":"saved-command"}));
            }
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/permission_store.cjs"))
        .arg(&root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            json!({"key":key.to_base64().as_str(),"native":native,"cases":cases})
                .to_string()
                .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(original["nativeOpened"], json!({"rules":["NATIVE_GRANT"]}));
    assert_eq!(
        key.open(&serde_json::from_value(original["originalSealed"]["sealed"].clone()).unwrap())
            .unwrap(),
        json!({"rules":["ORIGINAL_WEBCRYPTO_GRANT"]})
    );
    for (case, source) in cases.iter().zip(original["cases"].as_array().unwrap()) {
        let fixture = Fixture::new();
        let protected = case["protected"] == true;
        let locked = case["locked"] == true;
        let gone = case["gone"] == true;
        fixture
            .1
            .write(
                "index",
                &if gone {
                    json!({"chats":[]})
                } else if protected {
                    json!({"chats":[{"id":"owner","lock":{"salt":"fixture"}}]})
                } else {
                    json!({"chats":[{"id":"owner"}]})
                },
            )
            .unwrap();
        if !case["before"].is_null() {
            fixture
                .1
                .write("permissions/owner", &case["before"])
                .unwrap();
        }
        let grants = Grants::new(
            fixture.1.clone(),
            "owner".into(),
            if protected && !locked {
                Some(key.clone())
            } else {
                None
            },
        );
        let result = match case["operation"].as_str().unwrap() {
            "read" => {
                if gone || locked {
                    Ok(json!([]))
                } else {
                    grants.rules().map(|v| json!(v))
                }
            }
            "reset" => grants.reset().map(|_| json!(true)),
            _ => {
                let result = grants.allow_unless(case["rule"].as_str().unwrap(), || {
                    if case["failure"] == true {
                        let file = fixture.0.join("store/permissions/owner.json");
                        if file.exists() {
                            fs::remove_file(&file).unwrap();
                        }
                        fs::create_dir_all(&file).unwrap();
                    }
                    case["cancelled"] == true
                });
                match result {
                    Ok(()) => Ok(json!(true)),
                    Err(_) if gone || locked => Ok(json!(false)),
                    Err(error) => Err(error),
                }
            }
        };
        assert_eq!(result.is_err(), source["error"] == true, "{case}");
        if let Ok(value) = result {
            assert_eq!(value, source["value"], "{case}");
        }
        if case["failure"] == true && case["operation"] == "allow" && !gone && !locked {
            continue;
        }
        let after = fixture.1.read("permissions/owner").unwrap();
        let after=after.map(|value|if let Some(sealed)=value.get("sealed"){json!({"version":value["version"],"body":key.open(&serde_json::from_value(sealed.clone()).unwrap()).unwrap()})}else{value}).unwrap_or(json!(null));
        assert_eq!(after, source["after"], "{case}");
    }
    println!("{} original Library permission cases matched", cases.len());
}
