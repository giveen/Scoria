use anyhow::{Result, bail};
use scoria::{
    permissions::Mode,
    rules::{ActionContext, ActionHost, HookContext, execute_action},
};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Mutex, atomic::AtomicBool},
};
struct Host<'a> {
    test: &'a Value,
    events: Mutex<Vec<Value>>,
}
impl Host<'_> {
    fn push(&self, value: Value) {
        self.events.lock().unwrap().push(value)
    }
}
impl ActionHost for Host<'_> {
    async fn run(&self, handler: Value, input: Value, effort: Option<Value>) -> Result<Value> {
        self.push(json!({"kind":"run","handler":handler,"input":input,"effort":effort}));
        if let Some(error) = self.test["runError"].as_str() {
            bail!("{error}")
        }
        Ok(self.test["result"].clone())
    }
    fn start_owned(&self, handler: Value, input: Value) -> Result<()> {
        self.push(json!({"kind":"start","handler":handler,"input":input}));
        Ok(())
    }
    async fn ask(&self, messages: Vec<Value>, action: &Value) -> Result<Value> {
        self.push(json!({"kind":"ask","messages":messages,"action":action}));
        if let Some(error) = self.test["askError"].as_str() {
            bail!("{error}")
        }
        Ok(self.test["answer"].clone())
    }
    fn can_ask(&self) -> bool {
        self.test["noAsk"] != true
    }
    fn notify(&self, rule: &Value, text: Value) -> Result<()> {
        self.push(json!({"kind":"notify","rule":rule,"text":text}));
        Ok(())
    }
    fn log(&self, line: Value) -> Result<()> {
        self.push(json!({"kind":"log","line":line}));
        Ok(())
    }
}
#[tokio::test]
async fn original_action_outcomes_and_host_requests_match() {
    let mut cases = vec![];
    let schema = scoria::rules::schema();
    for event in schema["events"].as_object().unwrap().keys() {
        for action in [
            json!({"type":"allow"}),
            json!({"type":"deny"}),
            json!({"type":"deny","reason":"Block ${path}, {command}, {extra.query} {missing}"}),
            json!({"type":"ask","reason":"{tool}"}),
            json!({"type":"context","text":"{tool_input.file_path} {tool_input.values} {tool_input.values.length} {tool_input.values.0} {tool_input.label.length}"}),
            json!({"type":"keepGoing"}),
            json!({"type":"stop"}),
            json!({"type":"notify","text":"{missing}"}),
            json!({"type":"notify","text":"Changed {path}"}),
            json!({"type":"log"}),
            json!({"type":"check","command":"test","shell":"bash"}),
            json!({"type":"check","command":"test","halt":true,"timeout":7}),
            json!({"type":"command","command":"script","async":false}),
            json!({"type":"http","url":"http://owned.invalid","async":true}),
            json!({"type":"command","command":"script","timeout":0}),
            json!({"type":"prompt","prompt":"Judge $ARGUMENTS; \\$ARGUMENTS; \\${path}"}),
            json!({"type":"prompt","prompt":"Judge without placeholder"}),
        ] {
            for result in [
                json!({"code":0,"stdout":"ok"}),
                json!({"code":2,"stderr":"not allowed","stdout":"details"}),
                json!({"code":1,"timedOut":true,"stdout":"x\n".repeat(50)}),
                json!({"code":null,"error":"fixture failure"}),
                json!({}),
            ] {
                cases.push(json!({"rule":{"id":"r1","name":"My rule"},"event":event,"action":action,"facts":{"tool":"read_file","tool_name":"Read","tool_input":{"file_path":"C:/original","values":[1,2],"label":"hi😀"},"command":"git push","path":"C:/original","extra":{"path":"C:/override","query":"needle"}},"context":{"chat":"owned-chat","cwd":"C:/owned","mode":"auto","effort":"high","lang":"fr"},"result":result,"answer":"{\"ok\":false,\"reason\":\"fix it\"}"}));
            }
        }
    }
    for event in ["PreToolUse", "Stop", "PostToolBatch"] {
        for flags in [
            json!({"runError":"fixture run error"}),
            json!({"askError":"fixture ask error"}),
            json!({"noAsk":true}),
        ] {
            for action in [
                json!({"type":"check","command":"test"}),
                json!({"type":"command","command":"script"}),
                json!({"type":"prompt","prompt":"judge"}),
            ] {
                let mut test = json!({"rule":{"name":"empty context"},"event":event,"action":action,"facts":{},"context":{"chat":"","cwd":"","mode":"ask","lang":"unknown"},"result":{"code":0},"answer":"{\"ok\":true}"});
                test.as_object_mut()
                    .unwrap()
                    .extend(flags.as_object().unwrap().clone());
                cases.push(test);
            }
        }
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/rules-action.cjs"))
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&cases).unwrap().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(expected.len(), cases.len());
    for (test, expected) in cases.iter().zip(expected) {
        let cancel = AtomicBool::new(false);
        let ctx = &test["context"];
        let host = Host {
            test,
            events: Mutex::new(vec![]),
        };
        let out = execute_action(
            &host,
            &test["rule"],
            &test["action"],
            test["event"].as_str().unwrap(),
            &test["facts"],
            ActionContext {
                hook: HookContext {
                    chat: ctx["chat"].as_str().unwrap(),
                    cwd: ctx["cwd"].as_str().unwrap(),
                    mode: Mode::saved(ctx["mode"].as_str().unwrap()),
                    effort: ctx.get("effort"),
                    agent: None,
                },
                lang: ctx["lang"].as_str().unwrap(),
                cancel: &cancel,
            },
        )
        .await
        .unwrap();
        assert_eq!(
            json!({"out":out,"events":host.events.into_inner().unwrap()}),
            expected,
            "{test}"
        );
    }
    assert_eq!(cases.len(), 1472);
}

#[tokio::test]
async fn cancelled_action_cannot_contact_host() {
    let test = json!({});
    let host = Host {
        test: &test,
        events: Mutex::new(vec![]),
    };
    let cancel = AtomicBool::new(true);
    let error = execute_action(
        &host,
        &json!({"name":"cancelled"}),
        &json!({"type":"command","command":"must never run"}),
        "PreToolUse",
        &json!({}),
        ActionContext {
            hook: HookContext::default(),
            lang: "en",
            cancel: &cancel,
        },
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("cancelled"));
    assert!(host.events.into_inner().unwrap().is_empty());
}
