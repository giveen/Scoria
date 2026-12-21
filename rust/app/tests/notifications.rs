use scoria::{
    notifications::{Notifications, Target, calendar_target, clip, plain, target},
    store::Store,
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, process::Command};

struct Fixture {
    root: PathBuf,
    store: Store,
}
impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("scoria-notify-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("reference")).unwrap();
        Self {
            store: Store::new(root.clone()),
            root,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn actual_electron_policy_plain_text_limits_sound_counts_and_protected_redaction_match() {
    let f = Fixture::new();
    let cases = json!([
        {"key":"chat:first","title":"  A title\nwith spaces ","text":"# Heading\n**Bold**, _italic_, ~~gone~~ and `code`.\n```rust\nsecret();\n```\n[Link](https://example.test) ![picture](photo.png)","looking":[]},
        {"key":"chat:first","title":"Repeated","text":"Another reply","looking":[]},
        {"key":"chat:second","title":"Visible","text":"Not notified","looking":["chat:second"]},
        {"key":"chat:first","title":"Read first","text":"Already looking","looking":["chat:first"]},
        {"key":"chat:second","title":"Quiet","text":"Quiet **answer**","looking":[],"config":{"on":true,"sound":false}},
        {"key":"chat:first","title":"Off","text":"Not counted","looking":[],"config":{"on":false,"sound":false}},
        {"key":"chat:private","title":"Secret protected title","text":"Secret protected message","looking":[],"private":true,"config":{"on":true,"sound":true}},
        {"key":"chat:long","title":"A title that is longer than sixty UTF16 units and should end in an ellipsis","text":"Long repeated words. Long repeated words. Long repeated words. Long repeated words. Long repeated words. Long repeated words. Long repeated words. Long repeated words. Long repeated words. Long repeated words.","looking":[]},
        {"key":"chat:unicode","title":"\u{feff}Kept 🦀 Unicode\u{feff}","text":"\u{85}Kept\u{85}\n\n> quoted\r\n1. numbered\u{2028}# Unicode heading\u{2029}* List end\u{feff}","looking":[]},
        {"key":"chat:unfinished","title":"","text":"Before ```unclosed\nEverything fenced","looking":[]}
    ]);
    let input = f.root.join("input.json");
    fs::write(&input, serde_json::to_vec(&cases).unwrap()).unwrap();
    let script = f.root.join("reference.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
(async()=>{const repo=process.argv[2],root=process.argv[3],cases=JSON.parse(fs.readFileSync(process.argv[4]));const handlers=new Map(),notes=[];let looking=[],played=0;
class Notification{static isSupported(){return true}constructor(options){this.options=options}on(){}show(){notes.push(this.options)}}
const electron={app:{getPath:()=>path.join(root,'reference'),setBadgeCount:()=>{}},ipcMain:{handle:(key,fn)=>handlers.set(key,fn),on:(key,fn)=>handlers.set(key,fn)},Notification,nativeImage:{}};
const desktop={module:{exports:{}},require:name=>name==='electron'?electron:require(name),process};vm.createContext(desktop);vm.runInContext(fs.readFileSync(path.join(repo,'desktop/notify.js'),'utf8'),desktop);
desktop.module.exports.setup({fromApp:()=>true,icon:'fixture',window:()=>null,open:()=>{}});
const scope={window:{openghost:{notify:{seen:keys=>handlers.get('notify:seen')({},keys),reply:async(...args)=>handlers.get('notify:reply')({},...args)}},addEventListener:()=>{}},document:{visibilityState:'visible',hasFocus:()=>true,addEventListener:()=>{}},Audio:class{play(){played++;return Promise.resolve()}}};vm.createContext(scope);vm.runInContext(fs.readFileSync(path.join(repo,'src/ui/notify.js'),'utf8'),scope);scope.window.Notify.watch(()=>looking);
let output=[];for(const item of cases){if(item.config)handlers.get('notify:set')({},item.config);looking=item.looking;scope.window.Notify.look();const before=notes.length,sounds=played;await scope.window.Notify.replied(item.key,item.private?'':item.title,item.private?'Locked chat':item.text);const note=notes.length>before?notes.at(-1):null;const count=vm.runInContext('total()',desktop);output.push({note:note?{key:item.key,title:note.title,body:note.body,sound:played>sounds}:null,count})}console.log(JSON.stringify(output))})().catch(error=>{console.error(error);process.exitCode=1});"#).unwrap();
    let output = Command::new("node")
        .arg(script)
        .arg(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg(&f.root)
        .arg(input)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let original: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    let service = Notifications::new(f.store.clone());
    for (index, item) in cases.as_array().unwrap().iter().enumerate() {
        if let Some(config) = item.get("config") {
            service
                .set(config["on"].as_bool(), config["sound"].as_bool())
                .unwrap();
        }
        service
            .looking(
                item["looking"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|key| key.as_str().unwrap().to_owned()),
            )
            .unwrap();
        let note = service
            .replied(
                item["key"].as_str().unwrap(),
                item["title"].as_str().unwrap(),
                item["text"].as_str().unwrap(),
                item["private"].as_bool().unwrap_or(false),
                "Locked chat",
            )
            .unwrap();
        assert_eq!(json!(note), original[index]["note"], "case {index}");
        assert_eq!(
            service.count().unwrap(),
            original[index]["count"],
            "count case {index}"
        );
    }
}

#[test]
fn notification_settings_preserve_unknown_fields_and_unread_is_transient() {
    let f = Fixture::new();
    f.store
        .write("notify", &json!({"on":true,"sound":true,"future":42}))
        .unwrap();
    let service = Notifications::new(f.store.clone());
    service.set(None, Some(false)).unwrap();
    assert_eq!(f.store.read("notify").unwrap().unwrap()["future"], 42);
    let note = service
        .replied("chat:first", "title", "text", false, "")
        .unwrap()
        .unwrap();
    assert!(!note.sound);
    assert_eq!(service.unread("chat:first").unwrap(), 1);
    let second = Notifications::new(f.store.clone());
    assert_eq!(second.count().unwrap(), 0);
    assert!(!second.config().unwrap().sound);
    service.set(Some(false), None).unwrap();
    assert_eq!(service.count().unwrap(), 0);
    assert_eq!(plain("[title](https://example.test)\n```hidden"), "title");
    assert_eq!(clip("  a   b  ", 60), "a b");
}

#[test]
fn notification_targets_route_chat_mini_and_calendar_keys() {
    assert_eq!(target("chat:abc"), Some(Target::Chat("abc".into())));
    assert_eq!(target("mini:small"), Some(Target::Mini("small".into())));
    assert_eq!(
        calendar_target("calendar:e1:2026-12-20T10:00"),
        Some(("e1".into(), "2026-12-20T10:00".into()))
    );
    assert_eq!(
        calendar_target("calendar:e1:2026-12-20"),
        Some(("e1".into(), "2026-12-20".into()))
    );
    // Entry ids may contain colons; the validated occurrence is the suffix.
    assert_eq!(
        calendar_target("calendar:some:entry:2026-12-20T23:59"),
        Some(("some:entry".into(), "2026-12-20T23:59".into()))
    );
    assert_eq!(
        target("calendar:e1:2026-12-20"),
        Some(Target::Calendar {
            id: "e1".into(),
            occurrence: "2026-12-20".into()
        })
    );
    for invalid in [
        "calendar:e1",
        "calendar::2026-12-20",
        "calendar:e1:2026-02-30",
        "calendar:e1:2026-12-20T24:00",
        "calendar:e1:2026-12-20T10:60",
        "calendar:e1:not-a-date",
        "other:key",
    ] {
        assert_eq!(calendar_target(invalid), None, "{invalid}");
        assert_eq!(target(invalid), None, "{invalid}");
    }
}
