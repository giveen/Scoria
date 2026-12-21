#!/usr/bin/env python3
"""Physical proof: plain Chat routine and calendar pills render and open their editors."""
import importlib.util
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "controls", Path(__file__).with_name("smoke-native-controls.py")
)
controls = importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)
state = controls.state


def main():
    output = ROOT / "rust/visual/native/plain-pills-smoke"
    output.mkdir(parents=True, exist_ok=True)
    report = {"checks": [], "error": None}
    try:
        with state.capture.NativeCapture(
            ROOT / "rust/app/target/debug/scoria", output, software=True
        ) as ui:
            report["binary_sha256"] = ui.binary_sha256
            profile = ui.temporary / "plain-pills-profile"
            (profile / "store/chats").mkdir(parents=True)
            project = ui.temporary / "plain-pills-project"
            project.mkdir()
            (profile / "store/native-preferences.json").write_text(
                json.dumps(
                    {
                        "nativeWorkspaceMode": "chat",
                        "provider": "custom",
                        "model": "pills-fixture",
                        "workspace": str(project),
                        "language": "en",
                    }
                )
            )
            chat = {
                "id": "pills-chat",
                "title": "PlainPillChat",
                "kind": "chat",
                "folder": str(project),
                "model": "pills-fixture",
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
            ran_at = 1_800_000_000_000
            (profile / "store/chats/pills-chat.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "messages": [
                            {
                                "role": "user",
                                "text": "PLAIN_PILL_CHAT_VIEW",
                                "content": "PLAIN_PILL_CHAT_VIEW",
                            },
                            {
                                "role": "assistant",
                                "text": "Here are the saved pills.",
                                "content": "Here are the saved pills.",
                            },
                            {
                                "role": "routine",
                                "kind": "changed",
                                "routine": "r-smoke",
                                "text": "ROUTINEPILL",
                                "say": "Every day at 9:00 AM",
                            },
                            {
                                "role": "user",
                                "text": "RANPILL",
                                "content": "RANPILL",
                                "routine": {"id": "r-smoke", "at": ran_at},
                                "at": ran_at + 60_000,
                            },
                            {
                                "role": "calendar",
                                "kind": "added",
                                "item": "c-smoke",
                                "key": "",
                                "title": "CALENDARPILL",
                                "when": "Tomorrow · 10:00",
                                "remind": 15,
                            },
                        ],
                        "tokens": 12,
                    }
                )
            )
            (profile / "store/routines.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "items": [
                            {
                                "id": "r-smoke",
                                "text": "ROUTINEPILL",
                                "chat": "pills-chat",
                                "own": False,
                                "effort": "high",
                                "rule": {"kind": "daily", "time": "09:00"},
                                "paused": False,
                                "by": "agent",
                                "created": 1,
                                "next": 1_900_000_000_000,
                                "last": 0,
                                "runs": 0,
                            }
                        ],
                    }
                )
            )
            (profile / "store/calendar.json").write_text(
                json.dumps(
                    {
                        "items": [
                            {
                                "id": "c-smoke",
                                "title": "CALENDARPILL",
                                "kind": "task",
                                "date": "2026-12-20",
                                "time": "10:00",
                                "dur": None,
                                "remind": 15,
                                "done": False,
                                "doneKeys": [],
                                "priority": 0,
                                "by": "agent",
                                "chat": "pills-chat",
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
            f = state.Flow(ui, report, "plain-pills").start("empty", profile)
            try:
                controls.click_word(f, "PlainPillChat", max_x=240)
                observed = f.expect_text(
                    "Here are the saved pills.",
                    "Saved plain chat opens from the sidebar",
                )
                f.check(
                    "Routine changed pill renders label, chip, and task text",
                    "Routine changed" in observed
                    and "9:00" in observed
                    and "ROUTINEPILL" in observed.upper(),
                    observed,
                )
                observed = f.expect_text(
                    "RANPILL",
                    "Routine ran entry renders as a pill",
                )
                f.check(
                    "Routine ran pill shows the routine label and time",
                    "Routine" in observed,
                    observed,
                )
                observed = f.expect_text(
                    "CALENDARPILL", "Calendar pill renders in the transcript"
                )
                f.check(
                    "Calendar pill renders label, when chip, and title",
                    "calendar" in observed.casefold()
                    and "Tomorrow" in observed
                    and "10:00" in observed,
                    observed,
                )
                f.shot("routine-and-calendar-pills")

                controls.click_word(f, "ROUTINEPILL", min_x=300)
                observed = f.expect_text(
                    "Routine", "Routine pill opens the anchored routine editor"
                )
                f.check(
                    "Routine pill opens the matching routine editor",
                    "Task" in observed
                    and "ROUTINEPILL" in observed.upper()
                    and "Save" in observed,
                    observed,
                )
                f.shot("routine-editor-from-pill")
                controls.click_word(f, "PlainPillChat", max_x=240)
                f.expect_text(
                    "Here are the saved pills.",
                    "Sidebar chat returns from the routine editor to Chat",
                )
                controls.click_word(f, "RANPILL", min_x=300)
                observed = f.expect_text(
                    "Routine", "Routine ran pill opens the matching editor"
                )
                f.check(
                    "Routine ran pill opens the same saved task",
                    "Task" in observed and "ROUTINEPILL" in observed.upper(),
                    observed,
                )
                controls.click_word(f, "PlainPillChat", max_x=240)
                f.expect_text(
                    "Here are the saved pills.", "Chat returns before the calendar pill"
                )
                controls.click_word(f, "CALENDARPILL", min_x=300)
                observed = f.expect_text(
                    "Edit entry", "Calendar pill opens the calendar editor"
                )
                f.check(
                    "Calendar pill opens the saved entry",
                    "CALENDARPILL" in observed.upper() and "10:00" in observed,
                    observed,
                )
                f.shot("calendar-editor-from-pill")
                cal = state.read(profile / "store/calendar.json")
                f.check(
                    "Opening a calendar pill leaves saved data unchanged",
                    len(cal.get("items", [])) == 1
                    and cal["items"][0]["title"] == "CALENDARPILL",
                    cal,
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
