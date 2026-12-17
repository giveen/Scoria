use scoria::plan::proof::{self, GateContext, Journal, ProofIo};
use serde_json::{Value, json};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::{Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};
fn oracle(cases: &[Value]) -> Vec<Value> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut child = Command::new("node")
        .arg(root.join("rust/app/tests/support/plan-proof.cjs"))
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
        .write_all(serde_json::to_string(cases).unwrap().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
struct Io {
    values: Value,
    calls: Mutex<Vec<Value>>,
}
impl ProofIo for Io {
    fn has(&self, kind: &str) -> bool {
        self.values.get(kind).is_some()
    }
    async fn call(&self, kind: &str, args: Value) -> anyhow::Result<Value> {
        self.calls
            .lock()
            .unwrap()
            .push(json!({"kind":kind,"args":args}));
        let value = &self.values[kind];
        let value = if kind == "facts" && value.get("byPath").is_some() {
            value["byPath"]
                .get(args.as_str().unwrap_or_default())
                .cloned()
                .unwrap_or(Value::Null)
        } else {
            value.clone()
        };
        if let Some(error) = value["throw"].as_str() {
            anyhow::bail!("{error}")
        }
        Ok(value)
    }
}
fn change(path: &str, how: &str, by: &str) -> Value {
    json!({"kind":"change","path":path,"shown":path,"how":how,"by":by,"lines":40})
}
// Source has one Number type: copied metadata 0.0 serializes as 0 there.
fn source_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| source_equal(a, b))
        }
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, a)| b.get(key).is_some_and(|b| source_equal(a, b)))
        }
        _ => a == b,
    }
}
#[test]
fn source_split_surrogate_difference_is_explicit_and_has_no_replacement_character() {
    let facts = json!({"excerpt":"😀".repeat(400)});
    let original = oracle(&[json!({"op":"describeUnits","facts":facts})]);
    let mut units: Vec<u16> = original[0]["result"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap() as u16)
        .collect();
    // Source's 597-unit slice ends on an unpaired high surrogate before …”.
    let split = units.len() - 3;
    assert!((0xd800..=0xdbff).contains(&units[split]));
    units.remove(split);
    let native = proof::describe(&facts);
    assert_eq!(native.encode_utf16().collect::<Vec<_>>(), units);
    assert!(!native.contains('\u{fffd}'));
}
#[test]
fn source_observation_audit_and_presentation_helpers_match() {
    let mut cases = vec![];
    for (name, args, output) in [
        (
            "write_file",
            json!({"path":"src/a.rs","content":"one\ntwo\n"}),
            "Created owned",
        ),
        (
            "edit_file",
            json!({"path":"a.txt","new_string":"new"}),
            "Changed",
        ),
        ("read_file", json!({"path":"a.txt"}), "Read words"),
        ("list_files", json!({}), "Listing"),
        ("pdf_pages", json!({"path":"a.pdf"}), "Pages"),
        (
            "run_bash",
            json!({"command":"cargo test"}),
            "Exit code -1\nFailed",
        ),
        ("git", json!({"args":["status","a b"]}), "Exit code 0\nDone"),
        (
            "fetch_url",
            json!({"url":"https://owned.invalid"}),
            "Read page",
        ),
        ("web_search", json!({"query":"test"}), "Search text"),
        ("find_media", json!({}), "Media text"),
        (
            "browser_click",
            json!({}),
            "URL: http://localhost:3000\nPage: Owned title\nText",
        ),
        (
            "browser_read",
            json!({}),
            "https://owned.invalid/page\nPage: Owned",
        ),
        (
            "show_pictures",
            json!({"pictures":[{"path":"a.png"},{"url":"ignored"}]}),
            "Shown",
        ),
        ("unknown", json!({}), "Nothing"),
        (
            "browser_read",
            json!({}),
            "ignored\rURL: https://owned.invalid/x\u{2028}Page: Unicode title\u{2029}next",
        ),
        (
            "browser_read",
            json!({}),
            "URL: https://owned.invalid/x\r\nPage: CRLF title\r\nnext",
        ),
    ] {
        for worked in [false, true] {
            for raw in [args.clone(), json!(args.to_string())] {
                cases.push(json!({"op":"read","name":name,"args":raw,"output":output,"worked":worked,"shell":"run_bash","prefix":"/owned/"}));
            }
        }
    }
    for file in [
        "C:\\Owned folder\\é#.pdf",
        "/owned/file name?.md",
        "relative😀.txt",
        "\\\\server\\share\\file.txt",
    ] {
        cases.push(json!({"op":"file","file":file}));
    }
    for facts in [
        json!({}),
        json!({"kind":"PDF","pages":1,"slides":2,"rows":5,"words":0,"excerpt":"  Owned   words  "}),
        json!({"sheets":[{"name":"Sheet","rows":3}],"headings":["A","B"],"binary":true}),
        json!({"excerpt":format!("a{}","😀".repeat(400))}),
        json!({"pages":1.0,"slides":1.0,"words":0.0}),
    ] {
        cases.push(json!({"op":"describe","facts":facts}));
    }
    for answer in [
        json!("before {\"unmet\":[\"  missing title \",\"\",null,3]} after"),
        json!("{}{}"),
        json!("no JSON"),
        json!("{\"unmet\":[]}"),
    ] {
        cases.push(json!({"op":"verdict","answer":answer}));
    }
    let events = vec![
        json!({"kind":"opened","url":"https://www.owned.invalid/path/","text":"A trustworthy quotation with enough letters to count here."}),
        json!({"kind":"searched","text":"Source search"}),
        json!({"kind":"change","path":"own.md","text":"An invented quotation from the generated document itself."}),
    ];
    for text in [
        "See https://owned.invalid/path and https://missing.invalid/.",
        "\"A trustworthy quotation with enough letters to count here.\" https://owned.invalid/path",
        "\"An invented quotation from the generated document itself.\" https://missing.invalid",
        "> [!NOTE]\n> This is a long app callout and is not a quotation from a source.",
        "```text\nhttps://not-a-source.invalid\n``` ![image](https://picture.invalid/a.png)",
        "> 😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀😀",
        "> A wholly unsupported quotation of sufficient length in a block.",
    ] {
        for writ in [false, true] {
            cases.push(json!({"op":"sources","events":events,"texts":[text],"given":["The user's own words"],"writ":writ}));
        }
        cases.push(json!({"op":"audit","events":events,"answer":text,"given":[]}));
    }
    for name in ["plan", "skill", "write_file", "run_bash"] {
        for command in [
            "cargo test",
            "npm run build",
            "python3 -m pytest",
            "echo only",
            "épytest",
            "make all && echo done",
            "ſwift test",
            "maKe",
            "echo done\nmake",
        ] {
            cases.push(json!({"op":"saw","conv":{"planWork":2},"call":{"name":name,"shell":true,"args":json!({"command":command}).to_string(),"worked":true,"output":"Exit code 0\nPassed"}}));
        }
    }
    cases.push(json!({"op":"short","saw":[{"k":"word"},{"k":"read","file":"a"},{"k":"check","command":"test"},{"k":"check","command":"other"},{"k":"site"}]}));
    cases.push(json!({"op":"changes","prefix":"/owned/","found":{"added":["new"],"touched":["new","old"],"removed":["gone"]}}));
    cases.push(json!({"op":"moves","events":[change("old/a.txt","removed","command"),change("new/a.txt","added","command"),change("lost.txt","removed","command")]}));
    cases.push(json!({"op":"judge","request":"Owned request ".repeat(600),"docs":[{"shown":"report.md","facts":{"kind":"Markdown","text":"Actual document","excerpt":"Ignored excerpt","headings":["Owned"]}}]}));
    cases.push(json!({"op":"journal","actions":[{"events":(0..605).map(|n|json!({"kind":"look","path":n})).collect::<Vec<_>>()},{"close":true},{"events":[{"kind":"read","seq":0}]}]}));
    cases.push(json!({"op":"journal","actions":[{"events":[{"kind":"look"}]},{"close":true},{"begin":true},{"events":[{"kind":"check","code":0}]}]}));
    cases.push(json!({"op":"journal","actions":[{"events":[null,false,0,"",true,7,"abc",[1,2]]}]}));
    assert_eq!(cases.len(), 141);
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        let result = match case["op"].as_str().unwrap() {
            "read" => proof::read(
                case["name"].as_str().unwrap(),
                &case["args"],
                &case["output"],
                |path| json!(format!("/owned/{path}")),
                case["worked"] == true,
                "run_bash",
                true,
            ),
            "file" => json!(proof::file_url(&case["file"])),
            "describe" => json!(proof::describe(&case["facts"])),
            "judge" => json!(proof::judge_messages(
                &case["request"],
                case["docs"].as_array().unwrap()
            )),
            "journal" => {
                let mut journal = Journal::default();
                journal.begin();
                for action in case["actions"].as_array().unwrap() {
                    if action["close"] == true {
                        journal.closed();
                    } else if action["begin"] == true {
                        journal.begin();
                    } else {
                        journal.note(action["events"].as_array().unwrap());
                    }
                }
                json!({"planLog":journal.log,"planSeq":journal.seq,"planStep":journal.step,"planShown":journal.shown,"planSeen":journal.seen})
            }
            "verdict" => proof::verdict(&case["answer"]).unwrap_or(Value::Null),
            "short" => json!(proof::short(case["saw"].as_array().unwrap())),
            "changes" => json!(proof::changes(&case["found"], |path| json!(format!(
                "/owned/{path}"
            )))),
            "moves" => proof::moves(case["events"].as_array().unwrap()),
            "sources" => proof::sources(
                case["events"].as_array().unwrap(),
                &case["texts"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().into())
                    .collect::<Vec<_>>(),
                &case["given"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_str().unwrap().into())
                    .collect::<Vec<_>>(),
                case["writ"] == true,
            ),
            "audit" => {
                let journal = Journal {
                    log: case["events"].as_array().unwrap().clone(),
                    ..Default::default()
                };
                json!(proof::audit(
                    &journal,
                    case["answer"].as_str().unwrap(),
                    &[]
                ))
            }
            "saw" => {
                let mut conv = case["conv"].clone();
                let worked = scoria::plan::saw(&mut conv, &case["call"]);
                json!({"worked":worked,"conv":conv})
            }
            _ => unreachable!(),
        };
        assert_eq!(result, expected["result"], "{case}");
    }
}

#[tokio::test]
async fn cancellation_deadline_and_waiter_drop_release_pending_callback_without_commit() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct Pending {
        started: AtomicUsize,
        dropped: Arc<AtomicUsize>,
    }
    struct Lease(Arc<AtomicUsize>);
    impl Drop for Lease {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    impl ProofIo for Pending {
        fn has(&self, kind: &str) -> bool {
            kind == "facts"
        }
        async fn call(&self, _: &str, _: Value) -> anyhow::Result<Value> {
            let _lease = Lease(self.dropped.clone());
            self.started.fetch_add(1, Ordering::SeqCst);
            std::future::pending().await
        }
    }
    for mode in ["cancel", "deadline", "drop", "pre-cancel"] {
        let cancel = AtomicBool::new(mode == "pre-cancel");
        let mut journal = Journal::default();
        journal.begin();
        journal.note(&[change("report.md", "changed", "tool")]);
        let before = json!({"shown":journal.shown,"seen":journal.seen,"step":journal.step,"log":journal.log});
        let host = Pending {
            started: AtomicUsize::new(0),
            dropped: Arc::new(AtomicUsize::new(0)),
        };
        let deadline =
            Instant::now() + Duration::from_millis(if mode == "deadline" { 30 } else { 1000 });
        {
            let n = json!(1);
            let future = proof::gate(
                &mut journal,
                &n,
                GateContext {
                    last: false,
                    texts: &[],
                    given: &[],
                    vision: false,
                    cancel: &cancel,
                    deadline,
                },
                &host,
            );
            tokio::pin!(future);
            if mode == "cancel" || mode == "drop" {
                tokio::select! {result=&mut future=>panic!("premature {result:?}"),_=tokio::time::sleep(Duration::from_millis(20))=>{}}
                assert_eq!(host.started.load(Ordering::SeqCst), 1);
                if mode == "cancel" {
                    cancel.store(true, Ordering::Release);
                    assert!(future.await.unwrap_err().to_string().contains("cancelled"));
                }
            } else {
                let error = future.await.unwrap_err().to_string();
                assert!(error.contains(if mode == "deadline" {
                    "timed out"
                } else {
                    "cancelled"
                }));
            }
        }
        assert_eq!(
            host.dropped.load(Ordering::SeqCst),
            usize::from(mode != "pre-cancel")
        );
        assert_eq!(
            json!({"shown":journal.shown,"seen":journal.seen,"step":journal.step,"log":journal.log}),
            before
        );
    }
}
#[tokio::test]
async fn source_proof_gate_all_families_repeated_close_and_io_errors_match() {
    let scenarios = vec![
        json!({"events":[]}),
        json!({"events":[change("src/main.rs","changed","tool")]}),
        json!({"events":[change("src/main.rs","added","tool")],"io":{"project":{"checks":["cargo test"],"tests":true}}}),
        json!({"events":[change("src/main.rs","changed","tool"),{"kind":"check","command":"cargo test","code":1}],"io":{"project":{"checks":["cargo test"],"tests":true}}}),
        json!({"events":[change("src/main.rs","changed","tool"),{"kind":"check","command":"cargo test","code":0}],"io":{"project":{"checks":["cargo test"],"tests":true}}}),
        json!({"events":[change("src/main.rs","changed","tool"),{"kind":"look","path":"different"}],"io":{"project":{"throw":"project unavailable"}}}),
        json!({"events":[change("report.pdf","changed","tool")],"io":{"facts":{"exists":true,"kind":"PDF","pages":2,"words":30,"excerpt":"Owned text"},"pdf":{"images":[{"url":"data:owned"}]}}}),
        json!({"events":[change("report.md","changed","tool")],"io":{"facts":{"exists":false}}}),
        json!({"events":[change("report.md","changed","tool"),{"kind":"look","path":"report.md"}]}),
        json!({"events":[change("old/a.txt","removed","command"),change("new/a.txt","added","command"),change("old/b.txt","removed","command")]}),
        json!({"events":[{"kind":"opened","url":"https://www.owned.invalid/path/"},{"kind":"opened","url":"https://owned.invalid/path"}]}),
        json!({"events":[{"kind":"page","action":"click","ok":false,"said":"Owned failure"}]}),
        json!({"events":[change("index.html","changed","tool")],"io":{"glimpse":{"ok":true,"errors":["Owned console error"],"shots":[{"url":"data:owned"}]}}}),
        json!({"events":[{"kind":"server"}],"io":{"servers":[3000],"glimpse":{"throw":"server stopped"}}}),
        json!({"events":[change("report.md","changed","tool")],"last":true,"io":{"facts":{"exists":true,"text":"Document words","kind":"Markdown"},"judge":{"unmet":["Missing requested title"]}}}),
        json!({"events":[change("report.md","changed","tool")],"last":true,"io":{"facts":{"exists":true,"text":"Document words"},"judge":{"unmet":[]}}}),
        json!({"events":[{"kind":"searched","text":"Search words"}],"last":true,"texts":["See https://missing.invalid for details."]}),
        json!({"events":[change("src/main.rs","changed","tool"),{"kind":"check","command":"test","code":0.0}],"io":{"project":{"checks":["test"]}}}),
        json!({"events":(0..13).map(|n|change(&format!("old/{n}.txt"),"removed","command")).collect::<Vec<_>>()}),
        json!({"events":[change("own.txt","added","command"),change("own.txt","removed","command"),{"kind":"look","folder":true}]}),
        json!({"events":[change("report.pdf","changed","tool")],"io":{"facts":{"throw":"unreadable"},"pdf":{"throw":"no pages"}}}),
        json!({"events":[change("report.pdf","changed","tool")],"io":{"facts":{"exists":true},"pdf":{"throw":"no pages"}}}),
        json!({"events":[change("README.md","changed","tool"),change("src/a.rs","changed","tool")],"last":true,"io":{"facts":{"exists":true,"text":"Own readme"},"judge":{"throw":"must not call"}}}),
        json!({"events":[change("report.md","changed","tool")],"last":true,"io":{"facts":{"exists":true,"text":"Words"},"judge":{"throw":"judge failed"}}}),
        json!({"events":[{"kind":"searched","text":"Source"}],"last":true,"texts":["> This quotation never appeared on any page that was opened before."]}),
        json!({"events":[change("report.md","changed","tool")],"io":{"facts":{"exists":true,"words":30}},"operations":[{}, {"step":2}, {"events":[change("report.md","changed","tool")],"step":2}, {"close":true,"step":3}, {"begin":true,"step":1}]}),
    ];
    let mut cases = vec![];
    for scenario in scenarios {
        for vision in [false, true] {
            let mut case = scenario.clone();
            case["op"] = json!("gate");
            case["rounds"] = json!(3);
            case["vision"] = json!(vision);
            cases.push(case);
        }
    }
    assert_eq!(cases.len(), 52);
    let expected = oracle(&cases);
    for (case, expected) in cases.iter().zip(expected) {
        let mut journal = Journal::default();
        journal.begin();
        journal.note(case["events"].as_array().unwrap());
        let host = Io {
            values: case["io"].clone(),
            calls: Mutex::new(vec![]),
        };
        let texts = case["texts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let cancel = AtomicBool::new(false);
        let mut rounds = vec![];
        let default_operations = vec![json!({}); 3];
        for operation in case["operations"].as_array().unwrap_or(&default_operations) {
            if operation["begin"] == true {
                journal.begin();
            }
            if operation["close"] == true {
                journal.closed();
            }
            if let Some(events) = operation["events"].as_array() {
                journal.note(events);
            }
            let step = operation.get("step").cloned().unwrap_or(json!(1));
            rounds.push(
                proof::gate(
                    &mut journal,
                    &step,
                    GateContext {
                        last: case["last"] == true,
                        texts: &texts,
                        given: &[],
                        vision: case["vision"] == true,
                        cancel: &cancel,
                        deadline: Instant::now() + Duration::from_secs(5),
                    },
                    &host,
                )
                .await
                .unwrap(),
            );
        }
        let actual = json!({"rounds":rounds,"state":{"planLog":journal.log,"planSeq":journal.seq,"planStep":journal.step,"planShown":journal.shown,"planSeen":journal.seen}});
        assert!(
            source_equal(&actual, &expected["result"]),
            "{case}\nactual {actual}\nexpected {}",
            expected["result"]
        );
        assert_eq!(
            json!(*host.calls.lock().unwrap()),
            expected["calls"],
            "calls {case}"
        );
    }
}
