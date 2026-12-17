use scoria::rules_store::{LOG_MOST, RulesStore};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("scoria-rules-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> RulesStore {
        RulesStore::new(self.0.clone(), self.0.join("private")).unwrap()
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn clean(snapshot: scoria::rules_store::Snapshot) -> Value {
    let mut v = serde_json::to_value(snapshot).unwrap();
    v.as_object_mut().unwrap().remove("file");
    v.as_object_mut().unwrap().remove("digest");
    if v.get("error").is_some() {
        v["error"] = json!(true);
    }
    v
}
#[test]
fn storage_operations_match_actual_electron_source() {
    let users = json!([
        "null",
        "false",
        "0",
        "\"\"",
        "[]",
        "[1,2]",
        "\"abc\"",
        "{}",
        "{\"rules\":{},\"hooks\":false,\"extra\":{\"keep\":[1,2]}}",
        "{\"rules\":[{\"future\":true}],\"hooks\":{\"Stop\":[]},\"unknown\":17}",
        "\u{feff}{\"rules\":[]}",
        "{bad",
        "{\"error\":\"reserved\",\"unknown\":1}"
    ]);
    let source = Temp::new();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = std::process::Command::new("node")
        .arg(root.join("rust/app/tests/support/rules-backend.cjs"))
        .arg(&root)
        .arg(&source.0)
        .arg(json!({"mode":"storage","users":users}).to_string())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    let temp = Temp::new();
    let store = temp.store();
    fs::create_dir_all(temp.0.join("Scoria")).unwrap();
    let mut out = vec![];
    for test in users.as_array().unwrap() {
        fs::write(store.file(), test.as_str().unwrap()).unwrap();
        let before = clean(store.read_user());
        store
            .write_user(&[json!({"id":"saved","unknown":{"deep":7}})])
            .unwrap();
        out.push(json!({"before":before,"written":serde_json::from_slice::<Value>(&fs::read(store.file()).unwrap()).unwrap()}));
    }
    let folder = temp.0.join("project");
    fs::create_dir_all(&folder).unwrap();
    let pfile = folder.join(".openghost/rules.json");
    out.push(clean(store.project(&folder)));
    out.push(clean(
        store
            .write_project(&folder, &[json!({"id":"new"})])
            .unwrap(),
    ));
    fs::write(
        &pfile,
        json!({"rules":[{"id":"external"}],"hooks":{"Stop":[]},"unknown":[1,2]}).to_string(),
    )
    .unwrap();
    out.push(clean(store.project(&folder)));
    out.push(clean(
        store
            .write_project(&folder, &[json!({"id":"edited"})])
            .unwrap(),
    ));
    let hash = store.project(&folder).digest.unwrap();
    store.trust_project(&folder, &hash).unwrap();
    out.push(clean(store.project(&folder)));
    out.push(clean(
        store
            .write_project(&folder, &[json!({"id":"trusted edit"})])
            .unwrap(),
    ));
    use std::io::Write;
    fs::OpenOptions::new()
        .append(true)
        .open(pfile)
        .unwrap()
        .write_all(b" ")
        .unwrap();
    out.push(clean(store.project(&folder)));
    store
        .append_log_at(&json!({"at":7,"name":"older"}), 0)
        .unwrap();
    store
        .append_log_at(&json!({"at":9,"name":"newer"}), 0)
        .unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(temp.0.join("Scoria/rules.log"))
        .unwrap()
        .write_all(b"bad\n{\"at\":\"8\",\"name\":\"coerced\"}\n")
        .unwrap();
    out.push(json!(store.journal(8.)));
    assert_eq!(json!(out), expected);
}
#[test]
fn trust_review_is_bound_to_exact_bytes_and_untrusted_edits_stay_untrusted() {
    let temp = Temp::new();
    let store = temp.store();
    let folder = temp.0.join("project");
    fs::create_dir_all(folder.join(".openghost")).unwrap();
    let file = folder.join(".openghost/rules.json");
    fs::write(&file, b"{\"rules\":[]}").unwrap();
    let old = store.project(&folder).digest.unwrap();
    fs::write(&file, b"{\"rules\":[]} ").unwrap();
    assert!(store.trust_project(&folder, &old).is_err());
    assert_eq!(store.project(&folder).trusted, Some(false));
    let saved = store
        .write_project(&folder, &[json!({"command":"not executed"})])
        .unwrap();
    assert_eq!(saved.trusted, Some(false));
    assert!(
        store
            .trust_project(&folder, saved.digest.as_deref().unwrap())
            .unwrap()
            .trusted
            .unwrap()
    );
    fs::write(&file, b"\xef\xbb\xbf{\"rules\":[]} ").unwrap();
    assert_eq!(store.project(&folder).trusted, Some(false));
}
#[test]
fn discovery_is_read_only_and_journal_rotation_and_last_2000_are_bounded() {
    let temp = Temp::new();
    let store = temp.store();
    fs::create_dir_all(temp.0.join(".claude")).unwrap();
    let file = temp.0.join(".claude/settings.json");
    let bytes = b"{\"hooks\":{\"PreToolUse\":[{\"command\":\"never run\"}]},\"future\":9}";
    fs::write(&file, bytes).unwrap();
    assert_eq!(store.claude_imports(None).len(), 1);
    assert_eq!(fs::read(file).unwrap(), bytes);
    fs::create_dir_all(temp.0.join("Scoria")).unwrap();
    let log = temp.0.join("Scoria/rules.log");
    fs::write(&log, vec![b' '; LOG_MOST as usize]).unwrap();
    store.append_log_at(&json!({"n":0}), 1).unwrap();
    assert!(!log.with_extension("log.1").exists());
    store.append_log_at(&json!({"n":1}), 2).unwrap();
    assert!(temp.0.join("Scoria/rules.log.1").exists());
    for n in 2..2010 {
        store.append_log_at(&json!({"n":n}), n).unwrap();
    }
    let all = store.journal(0.);
    assert_eq!(all.len(), 2000);
    assert_eq!(all[0]["n"], 10);
    assert_eq!(all.last().unwrap()["n"], 2009);
}
#[cfg(unix)]
#[test]
fn symlinks_private_roots_and_nonregular_rules_are_rejected() {
    use std::os::unix::fs::symlink;
    let temp = Temp::new();
    let store = temp.store();
    fs::create_dir_all(temp.0.join("private/project")).unwrap();
    assert!(
        store
            .project(&temp.0.join("private/project"))
            .error
            .is_some()
    );
    let folder = temp.0.join("project");
    fs::create_dir_all(folder.join(".openghost")).unwrap();
    let outside = temp.0.join("sentinel");
    fs::write(&outside, b"unchanged").unwrap();
    symlink(&outside, folder.join(".openghost/rules.json")).unwrap();
    assert!(store.write_project(&folder, &[]).is_err());
    assert_eq!(fs::read(&outside).unwrap(), b"unchanged");
    fs::create_dir_all(temp.0.join("Scoria/rules.json")).unwrap();
    assert!(store.read_user().error.is_some());
    assert!(store.write_user(&[]).is_err());
}
