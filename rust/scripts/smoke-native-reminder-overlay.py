#!/usr/bin/env python3
"""Physical proof: reminder card over a plain chat, transcript pills, and Show opening the entry."""
import importlib.util
import json
import time
from datetime import datetime, timedelta
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "reminder_controls", Path(__file__).with_name("smoke-native-controls.py")
)
controls = importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)
state = controls.state


def main():
    output = ROOT / "rust/visual/native/reminder-smoke"
    output.mkdir(parents=True, exist_ok=True)
    report = {"checks": [], "error": None}
    try:
        with state.capture.NativeCapture(
            ROOT / "rust/app/target/debug/scoria", output, software=True
        ) as ui:
            report["binary_sha256"] = ui.binary_sha256
            profile = ui.temporary / "reminder-profile"
            (profile / "store/chats").mkdir(parents=True)
            project = ui.temporary / "reminder-project"
            project.mkdir()
            due = datetime.now() - timedelta(minutes=2)
            due_date, due_time = due.strftime("%Y-%m-%d"), due.strftime("%H:%M")
            occurrence = f"{due_date}T{due_time}"
            sent_key = f"smoke-reminder@{occurrence}"
            (profile / "store/native-preferences.json").write_text(
                json.dumps(
                    {
                        "nativeWorkspaceMode": "chat",
                        "provider": "custom",
                        "model": "reminder-fixture",
                        "workspace": str(project),
                        "language": "en",
                    }
                )
            )
            (profile / "store/memory.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "on": True,
                        "next": 2,
                        "items": [
                            {"id": "m1", "text": "Pill memory sentinel", "at": 0, "by": "user"}
                        ],
                    }
                )
            )
            chat = {
                "id": "reminder-chat",
                "title": "ReminderChat",
                "kind": "chat",
                "folder": str(project),
                "model": "reminder-fixture",
                "nativeProvider": "custom",
                "created": 0,
                "updated": 10,
            }
            (profile / "store/index.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "chats": [chat],
                        "folders": [],
                        "home": {"collapsed": False},
                    }
                )
            )
            (profile / "store/chats/reminder-chat.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "messages": [
                            {
                                "role": "user",
                                "text": "CHAT_VIEW_SENTINEL",
                                "content": "CHAT_VIEW_SENTINEL",
                            },
                            {
                                "role": "assistant",
                                "text": "Here is what I noted for you.",
                                "content": "Here is what I noted for you.",
                            },
                            {"role": "noted", "note": "n1", "text": "Pill note sentinel"},
                            {"role": "reminder", "note": "n2", "text": "Pill reminder sentinel"},
                            {"role": "memory", "text": "+ Pill memory sentinel"},
                        ],
                        "tokens": 12,
                    }
                )
            )
            (profile / "store/notes").mkdir()
            (profile / "store/notes/reminder-chat.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "next": 3,
                        "items": [
                            {"id": "n1", "text": "Pill note sentinel", "done": False},
                            {"id": "n2", "text": "Pill reminder sentinel", "done": False},
                        ],
                    }
                )
            )
            (profile / "store/calendar.json").write_text(
                json.dumps(
                    {
                        "items": [
                            {
                                "id": "smoke-reminder",
                                "title": "Overlay smoke reminder",
                                "kind": "task",
                                "date": due_date,
                                "time": due_time,
                                "dur": 30,
                                "remind": 0,
                                "done": False,
                                "doneKeys": [],
                                "priority": 0,
                                "by": "user",
                                "created": 0,
                                "updated": 0,
                            }
                        ],
                        "tags": [],
                        "feeds": [],
                        "sent": {},
                        "snoozed": [],
                    }
                )
            )
            f = state.Flow(ui, report, "reminder").start("empty", profile)
            try:
                controls.click_word(f, "ReminderChat", max_x=240)
                f.expect_text(
                    "Here is what I noted for you.",
                    "Saved plain chat opens from the sidebar",
                )
                observed = f.expect_text(
                    "Pill note sentinel",
                    "Source-style note pill renders in the transcript",
                )
                f.check(
                    "Noted and reminder pill labels render",
                    "Noted" in observed and "Reminder" in observed,
                    observed,
                )
                f.expect_text("Pill reminder sentinel", "Reminder pill text renders")
                f.expect_text("Memory updated", "Memory pill renders in the transcript")
                f.shot("pills-in-chat")
                state.capture.run(
                    [
                        "xdotool",
                        "mousemove",
                        "--window",
                        f.window,
                        "520",
                        "399",
                    ],
                    f.ui.env,
                )
                time.sleep(1.0)
                f.expect_text(
                    "Pill memory sentinel",
                    "Memory pill tooltip shows the changed record on hover",
                )
                f.shot("memory-pill-tooltip")
                observed = f.expect_text(
                    "Overlay smoke reminder", "Due reminder card appears over the chat"
                )
                f.check("Reminder card is shown while a chat is open", "Show" in observed, observed)
                f.shot("overlay-over-chat")
                cal = state.read(profile / "store/calendar.json")
                f.check(
                    "Reminder tick persisted the sent occurrence",
                    sent_key in cal.get("sent", {}),
                    {"sent": cal.get("sent")},
                )
                controls.click_word(f, "Show", min_x=800)
                observed = f.expect_text(
                    "Edit entry", "Show opens the reminder entry in the calendar editor"
                )
                f.check(
                    "Show removes the overlay and shows the chosen entry",
                    "Overlay smoke reminder" in observed
                    and "Title" in observed
                    and due_time in observed,
                    observed,
                )
                f.shot("show-opened-entry")
                cal_after = state.read(profile / "store/calendar.json")
                f.check(
                    "Show leaves the saved calendar entry intact",
                    cal_after["items"] == cal["items"]
                    and cal_after.get("sent") == cal.get("sent"),
                )
            finally:
                f.close()
    except BaseException as error:
        report["error"] = repr(error)
        raise
    finally:
        (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
