# Native calendar feeds and reminder parity

Reference: `desktop/calendar.js`, `src/calendar/calendar-ics.js`,
`src/calendar/calendar-hand.js`, `src/calendar/calendar-store.js` and
`desktop/notify.js`.

## Implemented

- `app/src/calendar.rs` now implements the Source feed lifecycle:
  - `normalize_feed_address` mirrors `Ics.address`: trims input, maps
    `webcal:`/`webcals:` to HTTPS and accepts only absolute HTTP(S) addresses.
  - `fetch_feed` uses the Source `Accept: text/calendar, */*` header, a 25-second
    request timeout, 10-second connect timeout, a five-redirect HTTP(S)-only
    limit, 8 MiB response cap and the `BEGIN:VCALENDAR` check. Error text is
    capped at 120 characters and removes the secret feed URL.
  - `Calendar::{add_feed, add_feed_with, update_feed, remove_feed,
    refresh_feed, refresh_feed_with, refresh_enabled_feeds}` keep Source feed
    fields (`id`, `name`, `url`, `tone`, `on`, `fetched`, `error`), persist
    cached entries in `calendar-feeds`, keep prior entries on refresh failure,
    enforce the 12-feed limit and reject duplicate normalized URLs.
  - `Calendar::{adopt_entries, import_ics_file}` copy entries once by UID with
    `by: "import"`, first alarm as reminder, source UID, moved/exdate data and
    described-zone conversion to local wall time; file import applies the 8 MiB
    cap and Source `big`/`read` error codes.
  - `Calendar::{restore, feed_entries, feed_snapshot, enabled_feeds}` restore
    deleted entries under the same id/creation/origin and preserve unknown
    stored fields; top-level calendar extras and per-item extras round-trip.
- `app/src/ui/calendar_panel.rs` adds:
  - a feed panel with enabled/disabled dots, cached-entry counts, stored error
    text, refresh/remove controls, keep-in-sync/copy-once modes, URL input,
    `.ics` file chooser and Source help text;
  - background feed fetch/refresh on GPUI background workers, persisted to the
    latest store state on completion, with a 30-minute periodic refresh from
    the existing reminder tick;
  - in-page reminder cards queued by the reminder tick with Later (5/10/30/60
    minutes), task Done, Show (opens the entry at its day) and Close actions;
    reminder choices are also editable on calendar entries and saved;
  - read-only feed event rows showing the source calendar name instead of
    opening an editable blank entry, plus undo for deleted entries.
- `app/src/calendar.rs` reminder notifications now use the Source non-silent
  behavior (`sound: true` goes through the existing notification sound
  facility), and `reminder_key`/`notifications::{target, calendar_target}` route
  `calendar:<id>:<occurrence>` keys (including ids with colons) for
  `Scoria::open_calendar_reminder` in `calendar_panel.rs`.

## UI integration status

- The native notification drain now routes `notifications::target(key)`:
  calendar keys call `Scoria::open_calendar_reminder(&key, window, cx)` and
  activate the window when opened; chat/mini keys use the existing chat open
  path.
- `calendar_reminder_tick` receives the window state: while the window is
  visible and active, it queues the in-page card and skips the system
  notification, matching Source. The reminder card renders over other app
  views at the top right (not only inside the calendar page).
- Reminder card Show now leaves any open overlay/settings and switches to the
  calendar view before opening the entry, including when the card appears over
  a chat. `smoke-native-reminder-overlay.py` physically checks this flow from an
  open plain chat (12/12 checks, including the memory pill tooltip on hover),
  and the viewed screenshots confirm Source note/reminder/memory pills with the
  reminder card over the chat.
- Web-channel `calendar:feed` and `calendar:feed-refresh` now call
  `Calendar::fetch_feed` / `add_feed_with` / `refresh_feed_with`, so redirect,
  timeout, size and URL-redacting error rules match the app path.
- Feed refresh runs from the existing reminder tick every 30 minutes and on
  initial load; direct OS power-resume/unlock hooks are not wired yet.
- Visual parity for the full Source calendar artwork, drag/move gestures,
  quick natural-language entry and popover motion is not part of this slice.

## Evidence

- `app/tests/calendar_reminders.rs`: 9 passing lead/late, all-day, recurring,
  snooze, persistence, next-time and localized wording cases, now asserting the
  non-silent reminder notification.
- `app/tests/calendar_feeds.rs`: 4 passing owned loopback HTTP tests for feed
  address normalization, subscribe/duplicate/update/toggle/refresh error/remove,
  cache/event integration, copy/import dedupe, restore/unknown fields and
  bounded fetch failures.
- `app/tests/notifications.rs`: 3 passing cases including target parsing for
  chat/mini/calendar keys and invalid keys.
- `app/tests/calendar_agent.rs`: 5 passing cases after the calendar changes.
- Combined-tree validation: `calendar_reminders` 9/9, `calendar_feeds` 4/4,
  `calendar_agent` 5/5, `notifications` 3/3, `web_channels` 5/5,
  `web_server` 5/5, `smoke-native-web.py` 25/25 and
  `smoke-native-workspaces.py` 34/34 passed; rustfmt and all-target Clippy with
  `-D warnings` passed.
