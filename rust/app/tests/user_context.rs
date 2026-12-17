use scoria::{
    attachments::{Attachment, Payload},
    store::Store,
    user_context::{MAX_FILES, UserContext, format_size, format_tokens},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

struct Fixture {
    root: PathBuf,
    store: Store,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-context-{}", uuid::Uuid::new_v4()));
        let store = Store::new(root.join("store"));
        fs::create_dir_all(&root).unwrap();
        Self { root, store }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn text(name: &str, path: &str, value: &str) -> Attachment {
    Attachment {
        name: name.into(),
        path: path.into(),
        size: value.len() as u64,
        payload: Payload {
            kind: "text".into(),
            text: value.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

#[test]
fn prompt_files_pictures_weights_and_decimal_sizes_match_actual_original_javascript() {
    let fixture = Fixture::new();
    let saved = json!({"version":1,"instructions":"\u{feff} Keep exact names 🦀. \n","files":[
        {"id":"text-one","name":"name<&\"\n🦀.txt","path":"/workspace/path<&\"\n.txt","size":1150,"kind":"text","chars":17,"truncated":true},
        {"id":"image-one","name":"image 📷.png","path":"/workspace/image.png","size":1250,"kind":"image","width":8,"height":8},
        {"id":"path-one","name":"archive.zip","path":"/workspace/archive.zip","size":1150000,"kind":"none"},
        {"id":"missing-one","name":"Missing payload","kind":"text"},
        {"id":"unknown-one","name":"Unknown kind","kind":"invalid"}
    ]});
    let payloads = json!({"context":saved,"context/text-one":{"text":"Raw <file> content & exact variables\nSecond line"},"context/image-one":{"url":"data:image/png;base64,AA=="}});
    for (key, value) in payloads.as_object().unwrap() {
        fixture.store.write(key, value).unwrap();
    }
    let messages = json!([{"role":"system","content":"System first"},{"role":"user","content":"User task","nativeUi":"retained"},{"role":"assistant","content":"Answer"}]);
    let sizes = [
        0,
        999,
        1000,
        1050,
        1150,
        1250,
        1550,
        9999,
        10000,
        1000000,
        1150000,
        1250000,
        1000000000,
        u64::MAX,
    ];
    let input = fixture.root.join("case.json");
    let chars = [0, 1, 3, 33, 3198, 3200, 3680, 4000, 31998, 32000, 200000];
    fs::write(
        &input,
        serde_json::to_vec(
            &json!({"store":payloads,"sizes":sizes,"chars":chars,"messages":messages}),
        )
        .unwrap(),
    )
    .unwrap();
    let script = fixture.root.join("reference.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm');
(async()=>{const input=JSON.parse(fs.readFileSync(process.argv[3],'utf8'));
const kinds=fs.readFileSync(process.argv[2]+'/src/core/file-kinds.js','utf8');
const format=kinds.slice(kinds.indexOf('function formatSize('),kinds.indexOf('// A video\'s length'));
const scope={window:{ChatStore:{read:async key=>input.store[key]??null}},setTimeout:()=>0,clearTimeout:()=>{}};vm.createContext(scope);
vm.runInContext(format+'window.FileKinds={formatSize};',scope);scope.FileKinds=scope.window.FileKinds;
vm.runInContext(fs.readFileSync(process.argv[2]+'/src/settings/user-context.js','utf8'),scope);
await scope.window.UserContext.ready;scope.messages=input.messages;
const helpers=fs.readFileSync(process.argv[2]+'/src/chat/chat-helpers.js','utf8');
vm.runInContext(helpers.slice(helpers.indexOf('function withPictures('),helpers.indexOf('// A pasted text keeps'))+`out={prompt:window.UserContext.prompt(),pictures:window.UserContext.pictures(),weight:window.UserContext.weight(),files:window.UserContext.files,messages:withPictures(messages,window.UserContext.pictures())};`,scope);
const general=fs.readFileSync(process.argv[2]+'/src/settings/settings-general.js','utf8');
vm.runInContext('const CHARS_PER_TOKEN=3.2;'+general.slice(general.indexOf('const tokens ='),general.indexOf('// The quick chat')),scope);
scope.chars=input.chars;scope.out.tokens=vm.runInContext('chars.map(tokens)',scope);
scope.out.sizes=input.sizes.map(scope.window.FileKinds.formatSize);console.log(JSON.stringify(scope.out));})().catch(error=>{console.error(error);process.exitCode=1});"#).unwrap();
    let output = Command::new("node")
        .arg(&script)
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Value = serde_json::from_slice(&output.stdout).unwrap();
    let snapshot = UserContext::new(fixture.store.clone()).snapshot().unwrap();
    assert_eq!(snapshot.prompt(), original["prompt"]);
    assert_eq!(json!(snapshot.pictures()), original["pictures"]);
    assert_eq!(snapshot.weight(), original["weight"].as_u64().unwrap());
    assert_eq!(json!(snapshot.files), original["files"]);
    assert_eq!(
        json!(snapshot.with_pictures(messages.as_array().unwrap())),
        original["messages"]
    );
    for (index, size) in sizes.into_iter().enumerate() {
        assert_eq!(format_size(size), original["sizes"][index], "size={size}");
    }
    for (index, count) in chars.into_iter().enumerate() {
        assert_eq!(
            format_tokens(count),
            original["tokens"][index],
            "chars={count}"
        );
    }
}

#[test]
fn added_files_survive_deleted_sources_replace_by_path_and_remove_the_old_cached_payload() {
    let fixture = Fixture::new();
    let context = UserContext::new(fixture.store.clone());
    let source = fixture.root.join("notes.txt");
    fs::write(&source, b"SOURCE_CONTEXT_VALUE").unwrap();
    let reader = scoria::attachments::AttachmentReader::new(vec![fixture.root.join("store")]);
    assert!(context.add(&[reader.read(&source)]).unwrap().is_empty());
    let before = context.snapshot().unwrap();
    let old_id = before.files[0]["id"].as_str().unwrap().to_owned();
    fs::remove_file(&source).unwrap();
    assert!(
        context
            .snapshot()
            .unwrap()
            .prompt()
            .contains("SOURCE_CONTEXT_VALUE")
    );
    context
        .add(&[text(
            "notes.txt",
            source.to_str().unwrap(),
            "UPDATED_SOURCE_CONTEXT_VALUE",
        )])
        .unwrap();
    let after = context.snapshot().unwrap();
    assert_eq!(after.files.len(), 1);
    assert_ne!(after.files[0]["id"], old_id);
    assert!(after.prompt().contains("UPDATED_SOURCE_CONTEXT_VALUE"));
    assert!(
        fixture
            .store
            .read(&format!("context/{old_id}"))
            .unwrap()
            .is_none()
    );
    let id = after.files[0]["id"].as_str().unwrap();
    assert!(context.remove(id).unwrap());
    assert!(!context.remove(id).unwrap());
    assert!(context.snapshot().unwrap().files.is_empty());
    assert!(
        fixture
            .store
            .read(&format!("context/{id}"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn file_count_weight_and_instruction_utf16_limits_are_enforced_without_losing_settings() {
    let fixture = Fixture::new();
    let context = UserContext::new(fixture.store.clone());
    let instructions = context.set_instructions(&"🦀".repeat(4001)).unwrap();
    assert_eq!(instructions, "🦀".repeat(4000));
    let large = "x".repeat(200_001);
    let skipped = context
        .add(&[text("oversize.txt", "/large", &large)])
        .unwrap();
    assert_eq!(skipped[0].reason, "size");
    assert!(context.snapshot().unwrap().files.is_empty());
    let files: Vec<_> = (0..MAX_FILES)
        .map(|index| {
            text(
                &format!("file{index}.txt"),
                &format!("/file{index}"),
                "value",
            )
        })
        .collect();
    assert!(context.add(&files).unwrap().is_empty());
    assert_eq!(
        context
            .add(&[text("extra.txt", "/extra", "value")])
            .unwrap()[0]
            .reason,
        "count"
    );
    assert!(
        context
            .add(&[text("file0.txt", "/file0", "replaced")])
            .unwrap()
            .is_empty()
    );
    assert_eq!(context.snapshot().unwrap().files.len(), MAX_FILES);
    assert_eq!(context.snapshot().unwrap().instructions, instructions);
}

#[test]
fn concurrent_windows_preserve_each_others_file_additions_and_instruction_edits() {
    let fixture = Fixture::new();
    let context = UserContext::new(fixture.store.clone());
    std::thread::scope(|scope| {
        for index in 0..8 {
            let context = context.clone();
            scope.spawn(move || {
                context
                    .add(&[text(
                        &format!("file{index}.txt"),
                        &format!("/file{index}"),
                        "value",
                    )])
                    .unwrap()
            });
        }
        let context = context.clone();
        scope.spawn(move || context.set_instructions("Concurrent instructions").unwrap());
    });
    let snapshot = context.snapshot().unwrap();
    assert_eq!(snapshot.files.len(), 8);
    assert_eq!(snapshot.instructions, "Concurrent instructions");
    assert_eq!(snapshot.payloads.len(), 8);
}
