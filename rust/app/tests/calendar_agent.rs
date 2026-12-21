use chrono::{Datelike, Duration as ChronoDuration, Local, NaiveDate};
use scoria::{
    agent::{self, AgentContext, AgentEvent, calendar_tools},
    calendar::Calendar,
    providers::ProviderConfig,
    store::Store,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    sync::atomic::AtomicBool,
    thread,
};

const CODES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("scoria-calendar-agent-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(path.join("workspace")).unwrap();
        fs::create_dir_all(path.join("profile")).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store::new(self.0.join("profile/store"))
    }
    fn scope(&self, quiet: bool, mode: scoria::permissions::Mode) -> AgentContext {
        AgentContext {
            project: false,
            plans: None,
            questions: None,
            quiet,
            rules: None,
            compaction: None,
            cwd: self.0.join("workspace"),
            private_root: self.0.join("profile"),
            permission_mode: scoria::permissions::ModeHandle::new(mode),
            permission_grants: None,
            mcp: Default::default(),
            skills: None,
            routines: None,
            helpers: None,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn server(replies: Vec<Value>) -> (String, thread::JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        let mut requests = Vec::new();
        for reply in replies {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            let split;
            loop {
                let n = socket.read(&mut buffer).unwrap();
                assert_ne!(n, 0);
                bytes.extend_from_slice(&buffer[..n]);
                if let Some(at) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&bytes[..at]);
                    let length = head
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|s| s.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= at + 4 + length {
                        split = (at + 4, length);
                        break;
                    }
                }
            }
            requests.push(serde_json::from_slice(&bytes[split.0..split.0 + split.1]).unwrap());
            let body = reply.to_string();
            write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body).unwrap();
        }
        requests
    });
    (address, thread)
}

fn call(name: &str, args: Value) -> Value {
    json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": format!("call-{name}"),
                    "type": "function",
                    "function": {"name": name, "arguments": args.to_string()}
                }]
            },
            "finish_reason": "tool_calls"
        }],
        "usage": {"total_tokens": 4}
    })
}

fn done() -> Value {
    json!({
        "choices": [{"message": {"content": "Finished"}, "finish_reason": "stop"}],
        "usage": {"total_tokens": 2}
    })
}

fn weekday_code(day: NaiveDate) -> &'static str {
    CODES[day.weekday().num_days_from_sunday() as usize]
}

fn day_key(day: NaiveDate) -> String {
    day.format("%Y-%m-%d").to_string()
}

#[test]
fn calendar_tool_round_trips_entries_and_validates_weekdays() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let now = Local::now().timestamp_millis();
    let today = Local::now().date_naive();
    let day = today + ChronoDuration::days(1);
    let other = today + ChronoDuration::days(2);
    let date = day_key(day);
    let other_date = day_key(other);

    // Weekday must be given and must match the date.
    let missing = calendar_tools::execute(
        &store,
        &json!({"action":"add","title":"Dentist","date":date}),
        now,
    )
    .unwrap();
    assert!(
        missing.starts_with("Error: give weekday with the date."),
        "{missing}"
    );
    let wrong = CODES
        .iter()
        .find(|code| **code != weekday_code(day))
        .unwrap();
    let mismatched = calendar_tools::execute(
        &store,
        &json!({"action":"add","title":"Dentist","date":date,"weekday":wrong}),
        now,
    )
    .unwrap();
    assert!(
        mismatched.starts_with("Error: ") && mismatched.contains("not a"),
        "{mismatched}"
    );
    assert!(Calendar::load(&store).unwrap().items.is_empty());

    let added = calendar_tools::execute(
        &store,
        &json!({
            "action":"add","title":"Dentist","kind":"event","date":date,
            "weekday":weekday_code(day),"time":"9:05","duration":30,
            "remind":15,"note":"Bring card","place":"Clinic","priority":2,"tag":"Health"
        }),
        now,
    )
    .unwrap();
    assert!(added.starts_with("Added "), "{added}");
    let mut cal = Calendar::load(&store).unwrap();
    assert_eq!(cal.items.len(), 1);
    let item = cal.items[0].clone();
    assert_eq!(item.title, "Dentist");
    assert_eq!(item.kind, "event");
    assert_eq!(item.date.as_deref(), Some(date.as_str()));
    assert_eq!(item.time.as_deref(), Some("09:05"));
    assert_eq!(item.dur, Some(30));
    assert_eq!(item.remind, Some(15));
    assert_eq!(item.priority, 2);
    assert_eq!(item.by, "agent");
    assert_eq!(item.place.as_deref(), Some("Clinic"));
    assert_eq!(item.note.as_deref(), Some("Bring card"));
    let tag_id = item.tag.clone().unwrap();
    let tag = cal
        .tags
        .iter()
        .find(|tag| tag["id"] == json!(tag_id))
        .unwrap();
    assert_eq!(tag["name"], "Health");
    assert_eq!(tag["tone"], "blue");

    let note = calendar_tools::note(&fixture.scope(false, scoria::permissions::Mode::Ask)).unwrap();
    assert!(note.starts_with("This note comes from the app, not from the user:"));
    assert!(note.contains("Dentist"));
    assert!(note.contains("reminder 15 min before"));
    assert!(note.contains("tag Health"));
    assert!(note.contains("at Clinic"));
    assert!(note.contains("medium priority"));
    assert!(note.contains("added by an agent"));

    let found =
        calendar_tools::execute(&store, &json!({"action":"find","from":date,"to":date}), now)
            .unwrap();
    assert!(
        found.contains("Dentist") && found.contains(&day.format("%A").to_string()),
        "{found}"
    );
    let missing_find = calendar_tools::execute(
        &store,
        &json!({"action":"find","from":other_date,"to":other_date}),
        now,
    )
    .unwrap();
    assert!(
        missing_find.starts_with("Nothing found from"),
        "{missing_find}"
    );

    let edited = calendar_tools::execute(
        &store,
        &json!({
            "action":"edit","id":item.id,"title":"Dentist visit",
            "repeat":{"freq":"weekly","interval":2,"days":[weekday_code(day)],"count":3}
        }),
        now,
    )
    .unwrap();
    assert!(edited.starts_with("Changed: "), "{edited}");
    cal = Calendar::load(&store).unwrap();
    let edited_item = cal.items.iter().find(|entry| entry.id == item.id).unwrap();
    assert_eq!(edited_item.title, "Dentist visit");
    let rule = edited_item.rule.clone().unwrap();
    assert_eq!(rule.freq, "weekly");
    assert_eq!(rule.interval, Some(2));
    assert_eq!(rule.byday[0].day, day.weekday().num_days_from_sunday());
    assert_eq!(rule.count, Some(3));

    let tick_event = calendar_tools::execute(
        &store,
        &json!({"action":"done","id":item.id,"occurrence":date}),
        now,
    )
    .unwrap();
    assert_eq!(
        tick_event,
        "Error: only a task can be ticked off; an event simply passes."
    );

    let moved = calendar_tools::execute(
        &store,
        &json!({"action":"move","id":item.id,"date":other_date,"weekday":weekday_code(other)}),
        now,
    )
    .unwrap();
    assert!(moved.starts_with("Moved: "), "{moved}");
    let moved_item = Calendar::load(&store)
        .unwrap()
        .items
        .into_iter()
        .find(|entry| entry.id == item.id)
        .unwrap();
    assert_eq!(moved_item.date.as_deref(), Some(other_date.as_str()));

    // Undated task: add, tick off, undo, and remove.
    let task = calendar_tools::execute(
        &store,
        &json!({"action":"add","title":"Call bank","kind":"task"}),
        now,
    )
    .unwrap();
    assert!(task.starts_with("Added "), "{task}");
    let mut cal = Calendar::load(&store).unwrap();
    let task_item = cal
        .items
        .iter()
        .find(|entry| entry.title == "Call bank")
        .unwrap()
        .clone();
    assert!(task_item.date.is_none());
    assert!(task_item.time.is_none());
    let note = calendar_tools::note(&fixture.scope(false, scoria::permissions::Mode::Ask)).unwrap();
    assert!(note.contains("Tasks with no day:"), "{note}");
    assert!(note.contains("Call bank"), "{note}");
    let ticked =
        calendar_tools::execute(&store, &json!({"action":"done","id":task_item.id}), now).unwrap();
    assert_eq!(ticked, "Ticked off: Call bank.");
    cal = Calendar::load(&store).unwrap();
    assert!(
        cal.items
            .iter()
            .find(|entry| entry.id == task_item.id)
            .unwrap()
            .done
    );
    let unticked = calendar_tools::execute(
        &store,
        &json!({"action":"done","id":task_item.id,"undone":true}),
        now,
    )
    .unwrap();
    assert_eq!(unticked, "Ticked back: Call bank.");
    let removed =
        calendar_tools::execute(&store, &json!({"action":"remove","id":task_item.id}), now)
            .unwrap();
    assert_eq!(removed, "Removed: Call bank.");
    assert!(
        !Calendar::load(&store)
            .unwrap()
            .items
            .iter()
            .any(|entry| entry.id == task_item.id)
    );
    let unknown =
        calendar_tools::execute(&store, &json!({"action":"remove","id":"missing"}), now).unwrap();
    assert!(
        unknown.starts_with("Error: there is no entry missing"),
        "{unknown}"
    );
    let feed = calendar_tools::execute(
        &store,
        &json!({"action":"remove","id":"google:event-1"}),
        now,
    )
    .unwrap();
    assert!(
        feed.starts_with("Error: that entry comes from another calendar"),
        "{feed}"
    );
}

#[test]
fn calendar_approval_matches_source_ownership_rules() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let today = day_key(Local::now().date_naive());
    let mut cal = Calendar::load(&store).unwrap();
    let user_id = cal
        .add(json!({"title":"User task","kind":"task","date":today}))
        .unwrap();
    let agent_id = cal
        .add(json!({"title":"Agent task","kind":"task","date":today,"by":"agent"}))
        .unwrap();
    cal.save(&store).unwrap();
    let ask = scoria::permissions::Mode::Ask;
    let auto = scoria::permissions::Mode::Auto;
    let full = scoria::permissions::Mode::Full;
    for mode in [ask, auto] {
        assert!(calendar_tools::needs_approval(
            &store,
            &json!({"action":"edit","id":user_id,"title":"New"}),
            mode
        ));
        assert!(calendar_tools::needs_approval(
            &store,
            &json!({"action":"move","id":user_id,"date":today}),
            mode
        ));
        assert!(calendar_tools::needs_approval(
            &store,
            &json!({"action":"remove","id":user_id}),
            mode
        ));
        assert!(!calendar_tools::needs_approval(
            &store,
            &json!({"action":"done","id":user_id}),
            mode
        ));
        assert!(!calendar_tools::needs_approval(
            &store,
            &json!({"action":"add","title":"New"}),
            mode
        ));
        assert!(!calendar_tools::needs_approval(
            &store,
            &json!({"action":"find"}),
            mode
        ));
        assert!(!calendar_tools::needs_approval(
            &store,
            &json!({"action":"edit","id":agent_id,"title":"New"}),
            mode
        ));
    }
    assert!(!calendar_tools::needs_approval(
        &store,
        &json!({"action":"remove","id":user_id}),
        full
    ));
    assert!(!calendar_tools::needs_approval(
        &store,
        &json!({"action":"edit","id":"missing","title":"New"}),
        ask
    ));
}

#[test]
fn agent_loop_exposes_calendar_note_and_approves_user_entry_changes_once() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let today = Local::now().date_naive();
    let today_key = day_key(today);
    let time = format!(
        "{:02}:{:02}",
        Local::now().format("%H"),
        Local::now().format("%M")
    );
    let mut cal = Calendar::load(&store).unwrap();
    let user_id = cal
        .add(json!({
            "title":"User task","kind":"task","date":today_key,"time":time,
            "weekday":weekday_code(today)
        }))
        .unwrap();
    cal.save(&store).unwrap();

    let (address, peer) = server(vec![
        call(
            "calendar",
            json!({"action":"edit","id":user_id,"title":"Agent changed"}),
        ),
        call("calendar", json!({"action":"done","id":user_id})),
        done(),
    ]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: address,
        model: "fixture".into(),
        ..Default::default()
    };
    let scope = fixture.scope(false, scoria::permissions::Mode::Ask);
    let mut approvals = Vec::new();
    agent::run(
        &config,
        &[json!({"role":"user","content":"Move my task and tick it off"})],
        "Fixture",
        &scope,
        |event| {
            if let AgentEvent::Approval {
                name,
                arguments,
                reply,
                ..
            } = event
            {
                approvals.push((name, arguments));
                reply.send(true).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(approvals.len(), 1, "only the user entry edit asks");
    assert_eq!(approvals[0].0, "calendar");
    assert_eq!(approvals[0].1["action"], "edit");
    let requests = peer.join().unwrap();
    let tools = requests[0]["tools"].as_array().unwrap();
    let schema = tools
        .iter()
        .find(|tool| tool["function"]["name"] == "calendar")
        .expect("calendar schema registered");
    assert_eq!(
        schema["function"]["parameters"]["required"],
        json!(["action"])
    );
    let first = serde_json::to_string(&requests[0]).unwrap();
    assert!(first.contains("This note comes from the app, not from the user"));
    assert!(first.contains("User task"));
    let second = serde_json::to_string(&requests[1]).unwrap();
    assert!(second.contains("Changed: "), "{second}");
    let third = serde_json::to_string(&requests[2]).unwrap();
    assert!(third.contains("Ticked off: Agent changed."), "{third}");
    let item = Calendar::load(&store)
        .unwrap()
        .items
        .into_iter()
        .find(|entry| entry.id == user_id)
        .unwrap();
    assert_eq!(item.title, "Agent changed");
    assert!(item.done);
    assert_eq!(item.by, "user");
}

#[test]
fn declined_calendar_change_leaves_the_entry_unchanged() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let today = Local::now().date_naive();
    let mut cal = Calendar::load(&store).unwrap();
    let user_id = cal
        .add(json!({"title":"Keep me","kind":"task","date":day_key(today)}))
        .unwrap();
    cal.save(&store).unwrap();
    let (address, peer) = server(vec![
        call("calendar", json!({"action":"remove","id":user_id})),
        done(),
    ]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: address,
        model: "fixture".into(),
        ..Default::default()
    };
    let scope = fixture.scope(false, scoria::permissions::Mode::Auto);
    let mut asked = 0;
    agent::run(
        &config,
        &[json!({"role":"user","content":"Remove it"})],
        "",
        &scope,
        |event| {
            if let AgentEvent::Approval { reply, .. } = event {
                asked += 1;
                reply.send(false).unwrap();
            }
        },
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(asked, 1);
    let requests = peer.join().unwrap();
    assert!(
        serde_json::to_string(&requests[1])
            .unwrap()
            .contains("declined")
    );
    let items = Calendar::load(&store).unwrap().items;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "Keep me");
}

#[test]
fn helper_scope_gets_no_calendar_tool_or_note() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let mut cal = Calendar::load(&store).unwrap();
    cal.add(json!({"title":"Visible task","kind":"task"}))
        .unwrap();
    cal.save(&store).unwrap();
    let scope = fixture.scope(true, scoria::permissions::Mode::Ask);
    assert!(!calendar_tools::enabled(&scope));
    assert!(calendar_tools::note(&scope).is_none());
    assert!(calendar_tools::enabled(
        &fixture.scope(false, scoria::permissions::Mode::Ask)
    ));
    let (address, peer) = server(vec![done()]);
    let config = ProviderConfig {
        id: "custom".into(),
        base_url: address,
        model: "fixture".into(),
        ..Default::default()
    };
    agent::run(
        &config,
        &[json!({"role":"user","content":"Noop"})],
        "",
        &scope,
        |_| {},
        &AtomicBool::new(false),
    )
    .unwrap();
    let requests = peer.join().unwrap();
    let text = serde_json::to_string(&requests[0]).unwrap();
    assert!(
        !requests[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["function"]["name"] == "calendar")
    );
    assert!(!text.contains("This note comes from the app, not from the user"));
}
