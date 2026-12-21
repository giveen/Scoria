//! Calendar reminders: Source lead/late windows, all-day nine o'clock, done and
//! recurrence rules, snooze, sent/snooze persistence, next-due time and words.
use scoria::{
    calendar::{
        Calendar, DueReminder, Wall, occurrences, reminder_notification, reminder_words, to_moment,
    },
    localization::Localizer,
    store::Store,
};
use serde_json::{Value, json};
use std::path::PathBuf;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "scoria-calendar-reminders-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn store(&self) -> Store {
        Store::new(self.0.clone())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn local_moment(y: i32, m: u32, d: u32, h: u32, mi: u32) -> i64 {
    to_moment(&Wall { y, m, d, h, mi }, &json!("local")).unwrap()
}

fn add_item(calendar: &mut Calendar, data: Value) -> String {
    calendar.add(data).unwrap()
}

fn day_event(title: &str, date: &str, time: &str, remind: i64) -> Value {
    json!({
        "title": title,
        "kind": "event",
        "date": date,
        "time": time,
        "dur": 60,
        "remind": remind
    })
}

#[test]
fn lead_time_and_ten_minute_late_window_match_source() {
    let mut calendar = Calendar::default();
    let id = add_item(
        &mut calendar,
        day_event("Design review", "2026-12-20", "10:00", 10),
    );
    let start = local_moment(2026, 12, 20, 10, 0);

    assert!(calendar.due_reminders(start - 10 * MINUTE - 1).is_empty());
    let due = calendar.due_reminders(start - 10 * MINUTE);
    assert_eq!(due.len(), 1);
    let one = &due[0];
    assert_eq!(one.id, id);
    assert_eq!(one.occurrence, "2026-12-20T10:00");
    assert_eq!(one.key, format!("{id}@2026-12-20T10:00"));
    assert_eq!(one.title, "Design review");
    assert_eq!(one.kind, "event");
    assert_eq!(one.begins, start);
    assert_eq!(one.end, start + HOUR);
    assert!(!one.all_day);
    assert!(!one.snoozed);
    assert_eq!(one.remind, Some(10));

    // Firing marks the reminder sent, so the next tick does not repeat it.
    let fired = calendar.fire_reminders(start - 10 * MINUTE);
    assert_eq!(fired, due);
    assert!(calendar.sent.contains_key(&one.key));
    assert!(calendar.due_reminders(start - 10 * MINUTE).is_empty());
    assert!(calendar.fire_reminders(start).is_empty());

    // A reminder with no lead is still due at its start time.
    let mut at_time = Calendar::default();
    add_item(&mut at_time, day_event("Call", "2026-12-20", "10:00", 0));
    assert!(at_time.due_reminders(start - 1).is_empty());
    assert_eq!(at_time.due_reminders(start).len(), 1);
    // The ten-minute late window still helps after sleep, and then expires.
    assert_eq!(at_time.due_reminders(start + 10 * MINUTE).len(), 1);
    assert!(at_time.due_reminders(start + 10 * MINUTE + 1).is_empty());
}

#[test]
fn all_day_entries_remind_at_nine_in_the_morning() {
    let mut calendar = Calendar::default();
    add_item(
        &mut calendar,
        json!({
            "title": "Renew passport",
            "kind": "task",
            "date": "2026-12-21",
            "remind": 0
        }),
    );
    let midnight = local_moment(2026, 12, 21, 0, 0);
    let nine = midnight + 9 * HOUR;
    assert!(calendar.due_reminders(nine - 1).is_empty());
    let due = calendar.due_reminders(nine);
    assert_eq!(due.len(), 1);
    assert!(due[0].all_day);
    assert_eq!(due[0].begins, nine);
    assert_eq!(due[0].kind, "task");

    let mut early = Calendar::default();
    add_item(
        &mut early,
        json!({
            "title": "Early all-day",
            "kind": "event",
            "date": "2026-12-21",
            "remind": 15
        }),
    );
    assert!(early.due_reminders(nine - 15 * MINUTE - 1).is_empty());
    assert_eq!(early.due_reminders(nine - 15 * MINUTE).len(), 1);

    // A timed entry is reminded from its own start, not nine o'clock.
    let mut timed = Calendar::default();
    add_item(&mut timed, day_event("Timed", "2026-12-21", "08:00", 0));
    let eight = local_moment(2026, 12, 21, 8, 0);
    assert!(timed.due_reminders(nine - 1).is_empty());
    assert_eq!(timed.due_reminders(eight).len(), 1);
}

#[test]
fn done_tasks_and_recurring_occurrences_match_source() {
    let first = local_moment(2026, 12, 20, 9, 0);
    let second = local_moment(2026, 12, 21, 9, 0);

    // A recurring task fires once per occurrence and can be ticked off by key.
    let mut recurring = Calendar::default();
    let id = add_item(
        &mut recurring,
        json!({
            "title": "Water plants",
            "kind": "task",
            "date": "2026-12-20",
            "time": "09:00",
            "rule": {"freq": "daily"},
            "remind": 0,
            "doneKeys": ["2026-12-20T09:00"]
        }),
    );
    let _ = id;
    assert!(recurring.due_reminders(first).is_empty());
    let next = recurring.fire_reminders(second);
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].occurrence, "2026-12-21T09:00");
    assert!(recurring.fire_reminders(second).is_empty());

    // A one-off task that is done never reminds.
    let mut one_off = Calendar::default();
    add_item(
        &mut one_off,
        json!({
            "title": "Pay bill",
            "kind": "task",
            "date": "2026-12-20",
            "time": "09:00",
            "remind": 0,
            "done": true
        }),
    );
    assert!(one_off.due_reminders(first).is_empty());

    // Done state does not suppress an event.
    let mut event = Calendar::default();
    add_item(
        &mut event,
        json!({
            "title": "Meeting",
            "kind": "event",
            "date": "2026-12-20",
            "time": "09:00",
            "remind": 0,
            "done": true
        }),
    );
    assert_eq!(event.due_reminders(first).len(), 1);

    // Each sent occurrence key expires only after eight days.
    let mut quiet = Calendar::default();
    add_item(&mut quiet, day_event("One time", "2026-12-20", "10:00", 0));
    add_item(
        &mut quiet,
        day_event("Exactly eight days", "2026-12-28", "10:00", 0),
    );
    add_item(
        &mut quiet,
        day_event("After eight days", "2026-12-28", "10:01", 0),
    );
    let start = local_moment(2026, 12, 20, 10, 0);
    let fired = quiet.fire_reminders(start);
    assert_eq!(fired.len(), 1);
    let sent_key = fired[0].key.clone();
    let eight_days = local_moment(2026, 12, 28, 10, 0);
    assert_eq!(quiet.fire_reminders(eight_days).len(), 1);
    assert!(quiet.sent.contains_key(&sent_key));
    // One more minute makes the first key older than eight days and it is forgotten.
    assert_eq!(quiet.fire_reminders(eight_days + MINUTE).len(), 1);
    assert!(!quiet.sent.contains_key(&sent_key));
}

#[test]
fn snooze_replaces_same_occurrence_clamps_minutes_and_fires_again() {
    let mut calendar = Calendar::default();
    let id = add_item(
        &mut calendar,
        day_event("Standup", "2026-12-20", "10:00", 0),
    );
    let start = local_moment(2026, 12, 20, 10, 0);
    let first = calendar.fire_reminders(start);
    assert_eq!(first.len(), 1);
    assert!(!first[0].snoozed);

    assert!(
        calendar
            .snooze(&id, "2026-12-20T10:00", 10.0, start)
            .unwrap()
    );
    assert!(calendar.due_reminders(start + 9 * MINUTE).is_empty());
    let snoozed = calendar.fire_reminders(start + 10 * MINUTE);
    assert_eq!(snoozed.len(), 1);
    assert!(snoozed[0].snoozed);
    assert_eq!(snoozed[0].key, first[0].key);
    assert!(calendar.snoozed.is_empty());
    assert!(calendar.fire_reminders(start + 10 * MINUTE + 1).is_empty());

    // Zero/absent minutes mean ten; the result is clamped to one minute and a day.
    let mut clamp = Calendar::default();
    let id = add_item(&mut clamp, day_event("Clamp", "2026-12-20", "10:00", 0));
    assert!(clamp.snooze(&id, "occ", 0.0, start).unwrap());
    assert_eq!(clamp.snoozed[0]["at"], start + 10 * MINUTE);
    assert!(clamp.snooze(&id, "occ", -5.0, start).unwrap());
    assert_eq!(clamp.snoozed.len(), 1);
    assert_eq!(clamp.snoozed[0]["at"], start + MINUTE);
    assert!(clamp.snooze(&id, "occ", 5000.0, start).unwrap());
    assert_eq!(clamp.snoozed[0]["at"], start + 24 * 60 * MINUTE);
    assert!(!clamp.snooze("missing", "occ", 10.0, start).unwrap());
    // Snoozed reminders for entries that were removed never fire.
    let mut orphan = Calendar::default();
    orphan
        .snoozed
        .push(json!({"id": "gone", "key": "occ", "at": start}));
    assert!(orphan.due_reminders(start + 1).is_empty());
}

#[test]
fn sent_and_snoozed_state_persists_in_the_original_calendar_format() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let mut calendar = Calendar::default();
    let id = add_item(
        &mut calendar,
        day_event("Persisted", "2026-12-20", "10:00", 0),
    );
    let start = local_moment(2026, 12, 20, 10, 0);
    calendar.fire_reminders(start);
    calendar
        .snooze(&id, "2026-12-20T10:00", 10.0, start)
        .unwrap();
    calendar.save(&store).unwrap();
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(fixture.0.join("calendar.json")).unwrap())
            .unwrap();
    assert_eq!(
        saved["sent"][format!("{id}@2026-12-20T10:00")],
        json!(start)
    );
    assert_eq!(
        saved["snoozed"],
        json!([{"id": id, "key": "2026-12-20T10:00", "at": start + 10 * MINUTE}])
    );

    let mut loaded = Calendar::load(&store).unwrap();
    assert!(loaded.due_reminders(start).is_empty());
    let fired = loaded.fire_reminders(start + 10 * MINUTE);
    assert_eq!(fired.len(), 1);
    assert!(fired[0].snoozed);
    loaded.save(&store).unwrap();
    let mut reloaded = Calendar::load(&store).unwrap();
    assert!(reloaded.snoozed.is_empty());
    assert!(reloaded.due_reminders(start + 10 * MINUTE).is_empty());

    // Moving an entry clears only its own sent keys.
    reloaded.update(&id, &json!({"time": "11:00"})).unwrap();
    assert!(
        !reloaded
            .sent
            .keys()
            .any(|key| key.starts_with(&format!("{id}@")))
    );
    // Deleting an entry drops its snoozes.
    reloaded
        .snooze(&id, "2026-12-20T11:00", 10.0, start)
        .unwrap();
    assert!(reloaded.delete(&id));
    assert!(reloaded.snoozed.is_empty());
}

#[test]
fn reminders_without_dates_or_with_remind_null_never_fire() {
    let mut calendar = Calendar::default();
    add_item(
        &mut calendar,
        json!({
            "title": "Someday task",
            "kind": "task",
            "remind": 0
        }),
    );
    add_item(
        &mut calendar,
        json!({
            "title": "No reminder",
            "kind": "event",
            "date": "2026-12-20",
            "time": "10:00",
            "remind": null
        }),
    );
    let start = local_moment(2026, 12, 20, 10, 0);
    assert!(calendar.due_reminders(start).is_empty());
    assert!(calendar.fire_reminders(start).is_empty());
    // No firing means no state write and no sent cleanup side effects.
    assert!(calendar.sent.is_empty());
}

#[test]
fn next_reminder_at_chooses_the_earliest_item_or_snooze() {
    let mut calendar = Calendar::default();
    add_item(&mut calendar, day_event("Later", "2026-12-20", "12:00", 30));
    let id = add_item(
        &mut calendar,
        day_event("Sooner", "2026-12-20", "10:00", 15),
    );
    let start = local_moment(2026, 12, 20, 10, 0);
    let sooner_at = start - 15 * MINUTE;
    assert_eq!(calendar.next_reminder_at(start - 2 * HOUR), Some(sooner_at));
    // Once that moment has passed, the later entry is next.
    let later_at = local_moment(2026, 12, 20, 12, 0) - 30 * MINUTE;
    assert_eq!(calendar.next_reminder_at(sooner_at), Some(later_at));
    // A pending snooze can be earlier than any item.
    calendar
        .snooze(&id, "2026-12-20T10:00", 5.0, sooner_at)
        .unwrap();
    assert_eq!(
        calendar.next_reminder_at(sooner_at),
        Some(sooner_at + 5 * MINUTE)
    );
    assert_eq!(calendar.next_reminder_at(later_at + 1), None);
}

#[test]
fn notification_words_follow_source_format_and_language() {
    let english = Localizer::new("en").unwrap().merged_dictionary();
    let start = local_moment(2026, 12, 20, 10, 0);
    let card = DueReminder {
        id: "e1".into(),
        occurrence: "2026-12-20T10:00".into(),
        key: "e1@2026-12-20T10:00".into(),
        title: "Design review".into(),
        kind: "event".into(),
        begins: start,
        end: start + HOUR,
        all_day: false,
        place: "Room 1".into(),
        tag: None,
        remind: Some(10),
        snoozed: false,
    };
    assert_eq!(
        reminder_words(&english, &card, start - 15 * MINUTE),
        (
            "In 15 min · Design review".into(),
            "10:00 – 11:00 · Room 1".into()
        )
    );
    assert_eq!(
        reminder_words(&english, &card, start + MINUTE).0,
        "Now · Design review"
    );
    assert_eq!(
        reminder_words(&english, &card, start - 125 * MINUTE).0,
        "In 2 h · Design review"
    );
    let mut all_day = card.clone();
    all_day.all_day = true;
    all_day.end = start + 24 * HOUR - HOUR;
    assert_eq!(
        reminder_words(&english, &all_day, start - 15 * MINUTE),
        ("All day · Design review".into(), "Room 1".into())
    );
    let mut no_place = card.clone();
    no_place.place.clear();
    assert_eq!(
        reminder_words(&english, &no_place, start - 15 * MINUTE).1,
        "10:00 – 11:00"
    );
    let mut zero_length = card.clone();
    zero_length.end = start;
    zero_length.place.clear();
    assert_eq!(
        reminder_words(&english, &zero_length, start - 15 * MINUTE).1,
        "10:00"
    );
    let mut long = card.clone();
    long.title = "x".repeat(200);
    long.place = "y".repeat(300);
    let (title, body) = reminder_words(&english, &long, start - 15 * MINUTE);
    assert_eq!(title.chars().count(), 120);
    assert_eq!(body.chars().count(), 180);

    let french = Localizer::new("fr").unwrap().merged_dictionary();
    let expected = format!(
        "{} · Design review",
        french["cal.inMin"].replace("{n}", "15")
    );
    assert_eq!(
        reminder_words(&french, &card, start - 15 * MINUTE).0,
        expected
    );

    let note = reminder_notification(&english, &card, start - 15 * MINUTE);
    assert_eq!(note.key, "calendar:e1:2026-12-20T10:00");
    assert_eq!(note.title, "In 15 min · Design review");
    assert_eq!(note.body, "10:00 – 11:00 · Room 1");
    assert_eq!(note.key, "calendar:e1:2026-12-20T10:00");
    assert!(note.sound);
}

#[test]
fn occurrences_match_reminder_schedule_bounds() {
    // A reminder for an occurrence outside the two-day search horizon is not due.
    let mut calendar = Calendar::default();
    add_item(&mut calendar, day_event("Far", "2026-12-25", "10:00", 0));
    let start = local_moment(2026, 12, 20, 10, 0);
    assert!(calendar.due_reminders(start).is_empty());
    // The occurrence helper still finds the entry when asked directly.
    let item = &calendar.items[0];
    let found = occurrences(item, start, start + 10 * 24 * HOUR, 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].title, "Far");
}
