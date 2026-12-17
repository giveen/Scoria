use scoria::{
    compaction as compact,
    providers::{CompletionOptions, ProviderConfig},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    sync::atomic::AtomicBool,
    thread,
};

#[test]
fn estimates_kept_turns_and_exact_data_match_the_actual_original_helpers() {
    let temp =
        std::env::temp_dir().join(format!("scoria-compact-reference-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&temp).unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let messages = json!([
        {"role":"user","content":"Original task with emoji 🦀 and itemA1"},
        {"role":"assistant","content":"First answer","steps":[{"role":"assistant","content":"Reading file","tool_calls":[{"id":"one","function":{"name":"read_file","arguments":"{\"path\":\"source.rs\"}"}}]},{"role":"tool","tool_call_id":"one","content":"COMPLETE_FILE_RESULTS"},{"role":"assistant","content":"Answer after tool"}]},
        {"role":"user","content":[{"type":"text","text":"User's next task"},{"type":"image_url","image_url":{"url":"data:image/png;base64,fixture"}}]},
        {"role":"assistant","content":"Current reply"},
        {"role":"user","text":"Pending request"}
    ]);
    let data = temp.join("data.json");
    fs::write(&data, serde_json::to_vec(&messages).unwrap()).unwrap();
    let script = temp.join("reference.cjs");
    fs::write(&script,r#"const fs=require('node:fs'),vm=require('node:vm');
const source=fs.readFileSync(process.argv[2]+'/src/chat/chat-helpers.js','utf8');
const take=(from,to)=>source.slice(source.indexOf(from),source.indexOf(to));
const scope={window:{},messages:JSON.parse(fs.readFileSync(process.argv[3],'utf8'))};vm.createContext(scope);
vm.runInContext('const CONTEXT={chars:3.2,image:1200};'+take('const COMPACT =','const REMOVE =')+take('const cut =','// Tool messages carry text only')+take('function estimate(','const textOf =')+take('const textOf =','// Long parts are shortened')+take('function exact(','// The transcript in parts')+take('function flat(','function settle(')+`
out={estimate:estimate(flat(messages)),span:keptSpan(messages),turns:[0,2,30,2000].map(room=>keptTurns(messages,room)),rooms:[0,1000,1000000].map(window=>compactRoom({window,output:12000})),exact:exact('Alpha1 Beta2 itemThree /tmp/file.rs x_y version7 ...path9. #Code10'),dropped:dropped('Alpha1 Beta2 Gamma3 Delta4 Epsilon5 Zeta6','Alpha1')};out.exact=[...out.exact];`,scope);
console.log(JSON.stringify(scope.out));"#).unwrap();
    let output = Command::new("node")
        .arg(script)
        .arg(root)
        .arg(data)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let expected: Value = serde_json::from_slice(&output.stdout).unwrap();
    let entries = messages.as_array().unwrap();
    assert_eq!(
        compact::estimate(&compact::flatten(entries)),
        expected["estimate"].as_u64().unwrap()
    );
    assert_eq!(json!(compact::kept_span(entries, 2, 2)), expected["span"]);
    for (index, room) in [0, 2, 30, 2000].into_iter().enumerate() {
        assert_eq!(
            json!(compact::kept_turns(entries, room)),
            expected["turns"][index]
        );
    }
    for (index, window) in [0, 1000, 1000000].into_iter().enumerate() {
        assert_eq!(
            compact::compact_room(window, 12000),
            expected["rooms"][index].as_u64().unwrap()
        );
    }
    assert_eq!(
        json!(compact::exact(
            "Alpha1 Beta2 itemThree /tmp/file.rs x_y version7 ...path9. #Code10"
        )),
        expected["exact"]
    );
    assert_eq!(
        json!(compact::dropped(
            "Alpha1 Beta2 Gamma3 Delta4 Epsilon5 Zeta6",
            "Alpha1"
        )),
        expected["dropped"]
    );
    fs::remove_dir_all(temp).unwrap();
}

#[test]
fn history_uses_latest_summary_without_losing_new_steps_or_reusing_bound_signatures() {
    let messages = vec![
        json!({"role":"user","content":"Original unsummarized task"}),
        json!({"role":"assistant","steps":[{"role":"assistant","content":"Calling","native":{"signature":"bound-to-old-history"},"reasoning_content":"signed","tool_calls":[{"id":"one","function":{"name":"read_file","arguments":"{}"}}]},{"role":"tool","tool_call_id":"one","content":"Saved result"}]}),
        json!({"role":"compact","summary":"TASK_SUMMARY","tail":2,"turns":1,"room":2000,"skills":"SKILL_WORD_FOR_WORD"}),
        json!({"role":"assistant","content":"After summary","native":{"signature":"valid-new-history"}}),
        json!({"role":"user","content":"Next task"}),
    ];
    let before = messages.clone();
    let history = compact::history(&messages);
    let text = serde_json::to_string(&history).unwrap();
    assert!(text.contains("TASK_SUMMARY"));
    assert!(text.contains("SKILL_WORD_FOR_WORD"));
    assert!(text.contains("Original unsummarized task"));
    assert!(text.contains("Saved result"));
    assert!(!text.contains("bound-to-old-history"));
    assert!(text.contains("valid-new-history"));
    assert_eq!(history.last().unwrap()["content"], "Next task");
    assert_eq!(messages, before);
}

fn server(replies: Vec<&'static str>) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let worker = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 4096];
            let body;
            loop {
                let count = socket.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                if let Some(split) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&bytes[..split]);
                    let length = header
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|n| n.trim().parse::<usize>().ok())
                        })
                        .unwrap();
                    if bytes.len() >= split + 4 + length {
                        body =
                            serde_json::from_slice::<Value>(&bytes[split + 4..split + 4 + length])
                                .unwrap();
                        break;
                    }
                }
            }
            requests.push(body);
            let response=json!({"choices":[{"message":{"content":reply},"finish_reason":"stop"}],"usage":{"total_tokens":3}}).to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",response.len(),response).unwrap();
        }
        requests
    });
    (address, worker)
}

#[test]
fn successful_summary_keeps_transcript_and_skills_and_uses_bounded_no_tool_requests() {
    let (address, peer) = server(vec!["Summary of original exact task"]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: address,
        model: "fixture".into(),
        ..Default::default()
    };
    let messages = vec![
        json!({"role":"user","content":"Keep /tmp/exact.rs and version17","nativeSkillInstructions":"EXACT_SKILL_INSTRUCTIONS"}),
        json!({"role":"assistant","content":"Completed first task"}),
    ];
    let before = messages.clone();
    let marker = compact::summarize(
        &config,
        &messages,
        128000,
        8000,
        0,
        &CompletionOptions::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(messages, before);
    assert_eq!(marker["role"], "compact");
    assert_eq!(marker["skills"], "EXACT_SKILL_INSTRUCTIONS");
    assert_eq!(marker["count"], 2);
    let requests = peer.join().unwrap();
    assert_eq!(requests[0]["max_tokens"], 8000);
    assert!(requests[0].get("tools").is_none());
    assert!(
        requests[0]["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("/tmp/exact.rs")
    );
}

#[test]
fn empty_summary_and_cancel_do_not_mutate_the_saved_history() {
    let (address, peer) = server(vec![""]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: address,
        model: "fixture".into(),
        ..Default::default()
    };
    let messages = vec![json!({"role":"user","content":"Never delete this task"})];
    let original = messages.clone();
    assert!(
        compact::summarize(
            &config,
            &messages,
            128000,
            8000,
            0,
            &CompletionOptions::default(),
            &AtomicBool::new(false)
        )
        .is_err()
    );
    peer.join().unwrap();
    assert_eq!(messages, original);
    assert!(
        compact::summarize(
            &config,
            &messages,
            128000,
            8000,
            0,
            &CompletionOptions::default(),
            &AtomicBool::new(true)
        )
        .is_err()
    );
    assert_eq!(messages, original);
}

#[test]
fn summary_retries_once_to_recover_exact_data_from_the_previous_summary() {
    let exact = "Alpha1 Beta2 Gamma3 Delta4 Epsilon5 Zeta6";
    let (address, peer) = server(vec![
        "A short generic summary",
        "Alpha1 Beta2 Gamma3 Delta4 Epsilon5 Zeta6 are still required",
    ]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: address,
        model: "fixture".into(),
        ..Default::default()
    };
    let messages = vec![
        json!({"role":"compact","summary":exact}),
        json!({"role":"user","content":"Keep working with those exact values"}),
        json!({"role":"assistant","content":"Checked the first item"}),
    ];
    let marker = compact::summarize(
        &config,
        &messages,
        128000,
        8000,
        0,
        &CompletionOptions::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = peer.join().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[1]["messages"][1]["content"]
            .as_str()
            .unwrap()
            .contains("Items of the summary before it")
    );
    assert!(compact::dropped(exact, marker["summary"].as_str().unwrap()).is_empty());
}

#[test]
fn multipart_summary_sends_the_complete_transcript_in_order_without_truncation() {
    let (address, peer) = server(vec!["Summary so far", "Summary so far", "Summary so far"]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: address,
        model: "fixture".into(),
        ..Default::default()
    };
    let source = format!("BEGIN_COMPLETE {} END_COMPLETE", "🦀Data123 ".repeat(2000));
    let messages = vec![json!({"role":"user","content":source})];
    let marker = compact::summarize(
        &config,
        &messages,
        6000,
        1000,
        0,
        &CompletionOptions::default(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = peer.join().unwrap();
    assert_eq!(requests.len(), 3);
    let mut joined = String::new();
    for (index, request) in requests.iter().enumerate() {
        let text = request["messages"][1]["content"].as_str().unwrap();
        joined.push_str(if index == 0 {
            text
        } else {
            text.strip_prefix("[Summary of what came before]\nSummary so far\n\n")
                .unwrap()
        });
    }
    assert_eq!(joined, format!("User: {source}\n\n"));
    assert_eq!(marker["nativeSummaryUsage"].as_array().unwrap().len(), 3);
}
