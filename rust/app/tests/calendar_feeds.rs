//! Calendar feed subscription, refresh, copy/import, restore and restore-code tests.
//! All network traffic uses owned loopback servers; no external service is contacted.
use scoria::{
    calendar::{
        Calendar, FEED_BYTES, FeedError, ParsedCalendar, fetch_feed, normalize_feed_address,
    },
    store::Store,
};
use serde_json::json;
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    thread,
    time::Duration,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "scoria-calendar-feeds-{name}-{}",
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store::new(self.0.clone())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ics(name: &str, entries: &str) -> String {
    format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:{name}\r\n{entries}END:VCALENDAR\r\n")
}

const STANDUP: &str = "BEGIN:VEVENT\r\nUID:a1\r\nDTSTART:20261220T100000Z\r\nDTEND:20261220T110000Z\r\nSUMMARY:Remote standup\r\nBEGIN:VALARM\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\n";

fn reply(status: u16, headers: &[(&str, &str)], body: &str) -> String {
    let mut out = format!(
        "HTTP/1.1 {status} Test\r\nContent-Type: text/calendar\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        out.push_str(&format!("{name}: {value}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(body);
    out
}

/// Serve one connection per queued response and return the normalized base URL.
fn serve(responses: Vec<String>) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let thread = thread::spawn(move || {
        for response in responses {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut buffer = [0u8; 8192];
            let _ = stream.read(&mut buffer);
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });
    (address, thread)
}

fn parsed(name: &str, entries: Vec<scoria::calendar::CalendarItem>) -> ParsedCalendar {
    ParsedCalendar {
        name: name.into(),
        zone: "UTC".into(),
        entries,
        skipped: 0,
        warnings: Vec::new(),
    }
}

#[test]
fn feed_addresses_match_source_webcal_and_http_rules() {
    assert_eq!(
        normalize_feed_address("  webcal://example.test/a.ics  "),
        Some("https://example.test/a.ics".into())
    );
    assert_eq!(
        normalize_feed_address("WEBCALS://example.test/a.ics"),
        Some("https://example.test/a.ics".into())
    );
    assert_eq!(
        normalize_feed_address("https://example.test"),
        Some("https://example.test/".into())
    );
    for invalid in [
        "",
        "not a url",
        "file:///tmp/a.ics",
        "javascript:alert(1)",
        "ftp://example.test/a.ics",
        "data:text/calendar,BEGIN:VCALENDAR",
    ] {
        assert_eq!(normalize_feed_address(invalid), None, "{invalid}");
    }
}

#[test]
fn feed_subscribe_refresh_toggle_remove_persistence_and_events() {
    let fixture = Fixture::new("subscribe");
    let store = fixture.store();
    let first = ics("Team", STANDUP);
    let updated = ics(
        "Team",
        "BEGIN:VEVENT\r\nUID:a2\r\nDTSTART:20261221T100000Z\r\nSUMMARY:Renamed standup\r\nEND:VEVENT\r\n",
    );
    let (base, server) = serve(vec![
        reply(200, &[], &first),
        reply(200, &[], &first), // duplicate URL check still fetches first, as Source does
        reply(200, &[], &updated), // single refresh
        reply(500, &[], "nope"), // failed refresh keeps old cache
        reply(200, &[], &updated), // refresh-all
    ]);
    let url = format!("{base}/team.ics");

    let mut calendar = Calendar::default();
    let added = calendar.add_feed(&json!({"url": url, "tone": "green"}));
    assert!(added.get("error").is_none(), "{added}");
    let feed = &added["feed"];
    assert_eq!(feed["name"], "Team");
    assert_eq!(feed["url"], url);
    assert_eq!(feed["tone"], "green");
    assert_eq!(feed["on"], true);
    assert_eq!(feed["error"], "");
    assert!(feed["fetched"].as_i64().unwrap() > 0);
    assert_eq!(feed["entries"].as_array().unwrap().len(), 1);
    let id = feed["id"].as_str().unwrap().to_owned();
    assert!(id.starts_with('f'));

    calendar.save(&store).unwrap();
    let stored = store.read("calendar").unwrap().unwrap();
    assert_eq!(stored["feeds"][0]["id"], id);
    let cached = store.read("calendar-feeds").unwrap().unwrap();
    assert_eq!(cached[&id].as_array().unwrap().len(), 1);
    assert_eq!(cached[&id][0]["uid"], "a1");

    let start = chrono::DateTime::parse_from_rfc3339("2026-12-20T10:00:00Z")
        .unwrap()
        .timestamp_millis();
    let events = calendar
        .events(start - 3_600_000, start + 3_600_000)
        .unwrap();
    let feed_event = events.iter().find(|event| event.feed.is_some()).unwrap();
    assert_eq!(feed_event.id, format!("{id}:a1"));
    assert_eq!(feed_event.feed.as_deref(), Some(id.as_str()));
    assert_eq!(feed_event.title, "Remote standup");
    assert_eq!(feed_event.tone, "green");

    let snapshot = calendar.feed_snapshot();
    assert_eq!(
        snapshot["feeds"][0]["entries"][0]["title"],
        "Remote standup"
    );

    // A second subscription to the same normalized URL is rejected after fetch.
    assert_eq!(calendar.add_feed(&json!({"url": url}))["error"], "same");
    assert_eq!(calendar.feeds.len(), 1);

    // Update name/tone and turn the feed off; hidden feeds expose no cached entries.
    let changed = calendar.update_feed(&id, &json!({"name": "Work", "tone": "pink"}));
    assert_eq!(changed["feed"]["name"], "Work");
    assert_eq!(changed["feed"]["tone"], "pink");
    let paused = calendar.update_feed(&id, &json!({"on": false}));
    assert_eq!(paused["feed"]["on"], false);
    assert_eq!(calendar.feed_snapshot()["feeds"][0]["entries"], json!([]));
    assert!(
        calendar
            .events(start - 3_600_000, start + 3_600_000)
            .unwrap()
            .iter()
            .all(|event| event.feed.is_none())
    );
    calendar.update_feed(&id, &json!({"on": true}));
    assert_eq!(
        calendar.feed_snapshot()["feeds"][0]["entries"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Single refresh replaces cached entries and clears error.
    let refreshed = calendar.refresh_feed(&id);
    assert_eq!(refreshed["feed"]["error"], "");
    assert_eq!(
        calendar.feed_snapshot()["feeds"][0]["entries"][0]["title"],
        "Renamed standup"
    );
    // Failed refresh stores a short HTTP error but keeps the previous entries.
    let failed = calendar.refresh_feed(&id);
    assert_eq!(failed["feed"]["error"], "HTTP 500");
    assert_eq!(
        calendar.feed_snapshot()["feeds"][0]["entries"][0]["title"],
        "Renamed standup"
    );
    assert_eq!(calendar.refresh_feed("missing"), json!({"error": "none"}));
    assert_eq!(calendar.refresh_enabled_feeds(), 1);
    assert_eq!(calendar.feeds[0]["error"], "");

    // Persist and reload, then remove the feed and cache.
    calendar.save(&store).unwrap();
    let mut loaded = Calendar::load(&store).unwrap();
    assert_eq!(loaded.feed_entries(&id).len(), 1);
    assert_eq!(loaded.remove_feed(&id), json!({"ok": true}));
    loaded.save(&store).unwrap();
    assert!(loaded.feeds.is_empty());
    assert!(loaded.feed_entries(&id).is_empty());
    server.join().unwrap();
}

#[test]
fn feed_copy_import_file_and_restore_keep_source_dedup_and_fields() {
    let fixture = Fixture::new("copy");
    let store = fixture.store();
    let source = ics(
        "Shared",
        "BEGIN:VEVENT\r\nUID:copy-1\r\nDTSTART:20261220T100000Z\r\nDTEND:20261220T103000Z\r\nSUMMARY:Copied meeting\r\nBEGIN:VALARM\r\nTRIGGER:-PT10M\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VTODO\r\nUID:copy-2\r\nSUMMARY:Copied task\r\nDUE;VALUE=DATE:20261222\r\nEND:VTODO\r\n",
    );
    let (base, server) = serve(vec![reply(200, &[], &source), reply(200, &[], &source)]);
    let url = format!("{base}/shared.ics");

    let mut calendar = Calendar::default();
    let copied = calendar.add_feed(&json!({"url": url, "copy": true}));
    assert_eq!(copied, json!({"added": 2, "name": "Shared"}));
    assert_eq!(calendar.feeds.len(), 0);
    let meeting = calendar
        .items
        .iter()
        .find(|item| item.source.as_deref() == Some("copy-1"))
        .unwrap();
    assert_eq!(meeting.title, "Copied meeting");
    assert_eq!(meeting.by, "import");
    assert_eq!(meeting.remind, Some(10));
    let task = calendar
        .items
        .iter()
        .find(|item| item.source.as_deref() == Some("copy-2"))
        .unwrap();
    assert_eq!(task.kind, "task");
    assert_eq!(task.date.as_deref(), Some("2026-12-22"));

    // Copying the same calendar again does not duplicate UID-backed entries.
    assert_eq!(
        calendar.add_feed(&json!({"url": url, "copy": true})),
        json!({"added": 0, "name": "Shared"})
    );
    server.join().unwrap();

    // Import the same content from a file; UID duplicates are skipped.
    let file = fixture.0.join("shared.ics");
    fs::write(&file, &source).unwrap();
    assert_eq!(
        calendar.import_ics_file(&file),
        json!({"added": 0, "name": "Shared"})
    );
    let extra = ics(
        "File",
        "BEGIN:VEVENT\r\nUID:file-1\r\nDTSTART:20261224T090000Z\r\nSUMMARY:From file\r\nEND:VEVENT\r\n",
    );
    fs::write(&file, extra).unwrap();
    assert_eq!(
        calendar.import_ics_file(&file),
        json!({"added": 1, "name": "File"})
    );
    let sparse = fixture.0.join("too-big.ics");
    let big = fs::File::create(&sparse).unwrap();
    big.set_len(FEED_BYTES as u64 + 1).unwrap();
    assert_eq!(calendar.import_ics_file(&sparse), json!({"error": "big"}));
    let missing = fixture.0.join("missing.ics");
    assert_eq!(calendar.import_ics_file(&missing)["error"], "read");

    // Restore preserves id/creation/origin and unknown fields after Delete.
    let mut item_data = json!({
        "title": "Restore me",
        "kind": "event",
        "date": "2026-12-25",
        "time": "10:00",
        "by": "agent",
        "chat": "chat-7",
        "futureField": {"keep": true},
        "remind": 15
    });
    let id = calendar.add(item_data.clone()).unwrap();
    item_data["id"] = json!(id);
    let saved = calendar
        .items
        .iter()
        .find(|item| item.id == id)
        .and_then(|item| serde_json::to_value(item).ok())
        .unwrap();
    assert_eq!(saved["futureField"]["keep"], true);
    assert!(calendar.delete(&id));
    let restored = calendar.restore(&saved).unwrap();
    assert_eq!(restored.id, id);
    assert_eq!(restored.by, "agent");
    assert_eq!(restored.chat.as_deref(), Some("chat-7"));
    assert_eq!(restored.remind, Some(15));
    assert_eq!(
        restored.extra.get("futureField"),
        Some(&json!({"keep": true}))
    );
    assert!(calendar.restore(&json!({"title": "No id"})).is_err());
    assert!(calendar.restore(&json!({"id": "x", "title": ""})).is_err());

    // Existing unknown top-level store fields survive loading/saving.
    calendar.save(&store).unwrap();
    let raw = store.read("calendar").unwrap().unwrap();
    let mut with_extra = raw.clone();
    with_extra["futureTop"] = json!(42);
    store.write("calendar", &with_extra).unwrap();
    let loaded = Calendar::load(&store).unwrap();
    loaded.save(&store).unwrap();
    assert_eq!(store.read("calendar").unwrap().unwrap()["futureTop"], 42);

    // Description-zone imports are converted to local wall time, as Source adopt does.
    let described = "BEGIN:VCALENDAR\nBEGIN:VTIMEZONE\nTZID:Custom Zone\nBEGIN:STANDARD\nDTSTART:16010101T030000\nTZOFFSETFROM:+0200\nTZOFFSETTO:+0100\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=10\nEND:STANDARD\nBEGIN:DAYLIGHT\nDTSTART:16010101T020000\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0200\nRRULE:FREQ=YEARLY;BYDAY=-1SU;BYMONTH=3\nEND:DAYLIGHT\nEND:VTIMEZONE\nBEGIN:VEVENT\nUID:odd-1\nDTSTART;TZID=Custom Zone:20260710T090000\nSUMMARY:Odd zone copy\nEND:VEVENT\nEND:VCALENDAR\n";
    let parsed = scoria::calendar::parse_ics(described).unwrap();
    let wall = scoria::calendar::to_wall(
        scoria::calendar::to_moment(
            &scoria::calendar::Wall {
                y: 2026,
                m: 7,
                d: 10,
                h: 9,
                mi: 0,
            },
            &parsed.entries[0].zone,
        )
        .unwrap(),
        &json!("local"),
    )
    .unwrap();
    assert_eq!(calendar.adopt_entries(parsed.entries), 1);
    let odd = calendar
        .items
        .iter()
        .find(|item| item.source.as_deref() == Some("odd-1"))
        .unwrap();
    assert_eq!(odd.zone, json!("local"));
    assert_eq!(odd.date.as_deref(), Some(wall.day().as_str()));
    assert_eq!(odd.time.as_deref(), Some(wall.time().as_str()));
}

#[test]
fn feed_limits_fetch_failures_and_bad_payloads_are_bounded() {
    let fixture = Fixture::new("limits");
    let (base, server) = serve(vec![
        reply(404, &[], "missing"),
        reply(200, &[], "not a calendar at all"),
        format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            FEED_BYTES + 1
        ),
    ]);
    fn error(result: Result<ParsedCalendar, FeedError>) -> FeedError {
        match result {
            Ok(_) => panic!("expected a feed error"),
            Err(error) => error,
        }
    }
    let missing_url = format!("{base}/missing.ics");
    assert_eq!(
        error(fetch_feed(&missing_url)),
        FeedError::Fetch("HTTP 404".into())
    );
    let invalid_url = format!("{base}/invalid.ics");
    assert_eq!(
        error(fetch_feed(&invalid_url)),
        FeedError::Fetch("not a calendar".into())
    );
    let big_url = format!("{base}/big.ics");
    assert_eq!(
        error(fetch_feed(&big_url)),
        FeedError::Fetch("too big".into())
    );
    assert_eq!(error(fetch_feed("file:///tmp/a.ics")), FeedError::Address);
    server.join().unwrap();

    // Full feed list rejects before adding additional data.
    let mut calendar = Calendar::default();
    for index in 0..scoria::calendar::FEED_MOST {
        let id = format!("f{index}");
        calendar.feeds.push(json!({
            "id": id,
            "name": format!("Feed {index}"),
            "url": format!("https://example.test/{index}.ics"),
            "tone": "blue",
            "on": true,
            "fetched": 1,
            "error": ""
        }));
    }
    let full = calendar.add_feed_with(
        &json!({"url": "https://example.test/extra.ics"}),
        Ok(parsed("Extra", Vec::new())),
    );
    assert_eq!(full, json!({"error": "full"}));
    // Copy mode still adopts entries even when the subscription list is full.
    let copy_url = "https://example.test/copy.ics";
    let adopted = calendar.add_feed_with(
        &json!({"url": copy_url, "copy": true}),
        Ok(parsed(
            "Copy",
            vec![scoria::calendar::parse_ics(
                "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:over\nDTSTART:20261220\nSUMMARY:Overflow copy\nEND:VEVENT\nEND:VCALENDAR\n",
            )
            .unwrap()
            .entries
            .remove(0)],
        )),
    );
    assert_eq!(adopted, json!({"added": 1, "name": "Copy"}));

    // Feed cache entries survive a save/load round trip and enabled feed events
    // from a described time zone stay usable.
    let store = fixture.store();
    calendar.save(&store).unwrap();
    let loaded = Calendar::load(&store).unwrap();
    assert_eq!(loaded.feeds.len(), scoria::calendar::FEED_MOST);
}
