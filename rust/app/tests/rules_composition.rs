use scoria::rules;
#[allow(dead_code)]
#[path = "../src/rules/composition.rs"]
mod composition;
#[allow(dead_code)]
#[path = "../src/js_value.rs"]
mod js_value;
use composition::{CompletionRequest, Composer, CompositionOptions};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    future::Future,
    io::Write,
    path::PathBuf,
    pin::Pin,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll},
    time::{Duration, Instant},
};
fn valid() -> Value {
    json!({"name":"Ask before push","event":"PreToolUse","matcher":"Bash|PowerShell","if":[{"field":"command","op":"contains","value":"git push"}],"then":[{"type":"ask"}]})
}
fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
async fn compare(cases: &[Value]) {
    eprintln!(
        "Comparing {} composition cases with actual Source",
        cases.len()
    );
    let mut process = Command::new("node")
        .arg(root().join("rust/app/tests/support/rules-composition.cjs"))
        .arg(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    process
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(cases).unwrap().as_bytes())
        .unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(expected.len(), cases.len());
    for (test, expected) in cases.iter().zip(expected) {
        let cancel = AtomicBool::new(false);
        let composer = Composer::new(test["platform"].as_str().unwrap_or(""), &cancel);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        let mut replies: VecDeque<_> = test["replies"].as_array().unwrap().clone().into();
        let mut complete = move |request: CompletionRequest| {
            assert!(request.deadline > Instant::now());
            seen.lock().unwrap().push(json!(request.messages));
            let next = replies.pop_front().unwrap_or(Value::Null);
            async move {
                if let Some(error) = next.get("throw") {
                    anyhow::bail!(js_value::string(error));
                }
                Ok(next)
            }
        };
        let options = CompositionOptions {
            language: test["lang"].as_str().unwrap_or("en"),
            places: test.get("places"),
        };
        let result = match test["op"].as_str().unwrap() {
            "shape" => Ok(
                json!({"shape":composition::composition_shape(test["platform"].as_str().unwrap_or(""))}),
            ),
            "compose" => composer.compose(&test["words"], options, complete).await,
            "revise" => {
                composer
                    .revise(&test["rule"], &test["words"], options, complete)
                    .await
            }
            "adapt" => composer.adapt(&test["rule"], options, complete).await,
            "chain" => match composer
                .compose(&test["words"], options, &mut complete)
                .await
            {
                Ok(first) => {
                    let next = composer
                        .revise(&first["rule"], &test["words"], options, &mut complete)
                        .await;
                    if let Ok(next) = &next {
                        assert_eq!(next["rule"]["id"], first["rule"]["id"]);
                    }
                    next
                }
                Err(error) => Err(error),
            },
            _ => panic!("Unknown operation"),
        };
        let actual = match result {
            Ok(mut result) => {
                if result["rule"].is_object()
                    && (test["op"] == "compose"
                        || !test["rule"].get("id").is_some_and(js_value::truthy))
                {
                    let id = result["rule"]["id"].as_str().unwrap();
                    assert!(id.starts_with('r') && id.len() > 10);
                    result["rule"]["id"] = json!("<generated>");
                }
                json!({"result":result,"calls":*calls.lock().unwrap()})
            }
            Err(error) => json!({"error":error.to_string(),"calls":*calls.lock().unwrap()}),
        };
        assert_eq!(js_value::normalized(actual), expected, "case {test}");
    }
}
#[tokio::test]
async fn source_prompts_languages_repairs_and_wrappers_match() {
    let valid = valid().to_string();
    let bad=json!({"name":"Broken","event":"Setup","matcher":"[","if":[{"field":"path","op":"matches","value":"(?i).*secret|private"}],"then":[{"type":"ask"}]}).to_string();
    let replies = [
        json!([valid]),
        json!(["not JSON", valid]),
        json!([bad, bad, valid]),
        json!([bad, bad, bad]),
        json!([false, null, "still not JSON"]),
    ];
    let rule = json!({"id":"original-id","scope":"project","on":false,"name":"Imported","event":"Setup","then":[{"type":"command","command":"echo kept","future":[2.0,null]}],"from":{"app":"claude-code","unknown":{"keep":true}},"future":{"number":1e20,"small":1e-7,"quote":"{ \" \\ [] }","10":"ten","2":"two"}});
    let mut cases = vec![];
    for platform in ["win32", "darwin", "linux", "unknown"] {
        for lang in ["en", "ru", "fr", "it", "pt", "uk", "zh", "de"] {
            for op in ["compose", "adapt", "revise"] {
                for replies in &replies {
                    cases.push(json!({"op":op,"platform":platform,"lang":lang,"words":" \u{feff}Never push without asking é😀\n","rule":rule,"places":{"Desktop":"C:\\Users\\Name\\OneDrive\\Bureau","Project":"/owned/project","10":"ten","2":"two"},"replies":replies}));
                }
            }
        }
    }
    compare(&cases).await;
}
#[tokio::test]
async fn source_falsy_words_places_ids_from_and_failure_rule_semantics_match() {
    let valid = valid().to_string();
    let bad = json!({"name":"Invalid result","event":"not an event","then":[]}).to_string();
    let mut cases = vec![];
    for words in [
        Value::Null,
        json!(false),
        json!(0),
        json!(7),
        json!([]),
        json!(["ask", "me"]),
        json!({}),
        json!("\u{85}keep\u{feff}"),
    ] {
        for places in [
            Value::Null,
            json!({}),
            json!([]),
            json!(["a", null]),
            json!("abc"),
            json!({"Home":null,"Desktop":false,"Workspace":[]}),
        ] {
            cases.push(json!({"op":"compose","platform":"linux","words":words,"places":places,"replies":[valid]}));
        }
    }
    for original in [
        Value::Null,
        json!({}),
        json!({"id":0,"on":null,"from":false}),
        json!({"id":"kept","on":false,"from":[]}),
        json!({"id":true,"on":0,"from":"abc"}),
        json!({"id":{"opaque":1},"on":"","from":{"adapted":false,"extra":17}}),
    ] {
        for op in ["adapt", "revise"] {
            for replies in [
                json!([valid]),
                json!([bad, bad, bad]),
                json!(["no", "no", "no"]),
            ] {
                cases.push(json!({"op":op,"platform":"win32","rule":original,"words":"change","replies":replies}));
            }
        }
    }
    compare(&cases).await;
}
#[tokio::test]
async fn callback_errors_propagate_without_a_repair_retry() {
    let mut cases = vec![];
    for op in ["compose", "adapt", "revise"] {
        for replies in [
            json!([{"throw":"completion failed"}]),
            json!(["bad",{"throw":"second failed"}]),
        ] {
            cases.push(
                json!({"op":op,"platform":"linux","rule":valid(),"words":"ask","replies":replies}),
            );
        }
    }
    compare(&cases).await;
}
#[tokio::test]
async fn newly_composed_rule_retains_source_property_order_in_revision_prompt() {
    let valid = valid().to_string();
    let bad = json!({"name":"Bad","event":"not real","then":[]}).to_string();
    let mut cases = vec![];
    for platform in ["win32", "darwin", "linux"] {
        for replies in [
            json!([valid, valid]),
            json!([valid, "bad JSON", valid]),
            json!([valid, bad, bad, bad]),
        ] {
            cases.push(json!({"op":"chain","platform":platform,"words":"ask","replies":replies}));
        }
    }
    compare(&cases).await;
}
#[tokio::test]
async fn recorded_shape_matches_actual_source_for_each_os_and_unknown_fallback() {
    use sha2::{Digest, Sha256};
    let asset: Value =
        serde_json::from_str(include_str!("../../assets/rules-composition.json")).unwrap();
    let source = std::fs::read(root().join("src/settings/rules.js")).unwrap();
    assert_eq!(
        asset["source_sha256"],
        format!("{:x}", Sha256::digest(source))
    );
    compare(
        &["win32", "darwin", "linux", "unknown"]
            .map(|platform| json!({"op":"shape","platform":platform,"replies":[]})),
    )
    .await;
}

struct OwnedPending {
    cancel: Arc<AtomicBool>,
    dropped: Arc<AtomicBool>,
}
impl Future for OwnedPending {
    type Output = anyhow::Result<Value>;
    fn poll(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Self::Output> {
        Poll::Pending
    }
}
impl Drop for OwnedPending {
    fn drop(&mut self) {
        assert!(
            self.cancel.load(Ordering::Acquire),
            "control must signal cancellation before callback work is dropped"
        );
        self.dropped.store(true, Ordering::Release);
    }
}
#[tokio::test]
async fn deadline_external_cancel_and_dropped_composer_drop_owned_completion_work() {
    for mode in ["deadline", "cancel", "drop"] {
        let cancel = AtomicBool::new(false);
        let dropped = Arc::new(AtomicBool::new(false));
        let seen = dropped.clone();
        let composer =
            Composer::with_deadline("linux", &cancel, Instant::now() + Duration::from_millis(50));
        let words = json!("ask");
        let mut work = Box::pin(composer.compose(
            &words,
            CompositionOptions::default(),
            move |request| OwnedPending {
                cancel: request.cancel,
                dropped: seen.clone(),
            },
        ));
        if mode == "drop" {
            tokio::select! {_=&mut work=>panic!("unexpected completion"),_=tokio::time::sleep(Duration::from_millis(5))=>{}}
            drop(work);
        } else {
            let trigger = async {
                if mode == "cancel" {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    cancel.store(true, Ordering::Release);
                }
            };
            let (result, ()) = tokio::join!(work, trigger);
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains(if mode == "cancel" {
                        "cancelled"
                    } else {
                        "timed out"
                    })
            );
        }
        assert!(dropped.load(Ordering::Acquire));
    }
}
#[tokio::test]
async fn already_cancelled_or_expired_never_calls_completion() {
    for expired in [false, true] {
        let cancel = AtomicBool::new(!expired);
        let composer =
            Composer::with_deadline("linux", &cancel, Instant::now() - Duration::from_millis(1));
        let result = composer
            .compose(&json!("ask"), CompositionOptions::default(), |_| async {
                panic!("must not call completion");
                #[allow(unreachable_code)]
                Ok(Value::Null)
            })
            .await;
        assert!(result.is_err());
    }
}
