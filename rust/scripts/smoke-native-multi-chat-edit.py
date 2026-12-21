#!/usr/bin/env python3
"""Physical proof: message editors stay open per chat across sidebar switches."""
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
    output = ROOT / "rust/visual/native/multi-chat-edit-smoke"
    output.mkdir(parents=True, exist_ok=True)
    report = {"checks": [], "error": None}
    try:
        with state.capture.NativeCapture(
            ROOT / "rust/app/target/debug/scoria", output, software=True
        ) as ui:
            report["binary_sha256"] = ui.binary_sha256
            profile = ui.temporary / "multi-edit-profile"
            (profile / "store/chats").mkdir(parents=True)
            project = ui.temporary / "multi-edit-project"
            project.mkdir()
            (profile / "store/native-preferences.json").write_text(
                json.dumps(
                    {
                        "nativeWorkspaceMode": "chat",
                        "provider": "custom",
                        "model": "edit-fixture",
                        "workspace": str(project),
                        "language": "en",
                    }
                )
            )
            chats = []
            paths = {}
            for chat_id, title, user_text, reply_text in [
                ("edit-a", "EDITORA", "UAORIGINAL", "ANSWERATEXT"),
                ("edit-b", "EDITORB", "UBORIGINAL", "ANSWERBTEXT"),
            ]:
                chats.append(
                    {
                        "id": chat_id,
                        "title": title,
                        "kind": "chat",
                        "folder": str(project),
                        "model": "edit-fixture",
                        "nativeProvider": "custom",
                        "created": 0,
                        "updated": 10,
                    }
                )
                path = profile / f"store/chats/{chat_id}.json"
                paths[chat_id] = path
                path.write_text(
                    json.dumps(
                        {
                            "version": 1,
                            "messages": [
                                {"role": "user", "text": user_text, "content": user_text},
                                {"role": "assistant", "text": reply_text, "content": reply_text},
                            ],
                            "tokens": 5,
                        }
                    )
                )
            (profile / "store/index.json").write_text(
                json.dumps(
                    {
                        "version": 1,
                        "chats": chats,
                        "folders": [],
                        "home": {"collapsed": False},
                    }
                )
            )
            f = state.Flow(ui, report, "multi-edit").start("empty", profile)
            try:
                controls.click_word(f, "EDITORA", max_x=240)
                f.expect_text("UAORIGINAL", "First saved chat opens")
                controls.click_word(f, "Edit", min_x=300)
                f.text("EDIT_A_PENDING")
                f.expect_text("EDIT_A_PENDING", "Typing replaces the first chat edit text")
                f.shot("a-editing")

                controls.click_word(f, "EDITORB", max_x=240)
                f.expect_text("UBORIGINAL", "Second saved chat opens from the sidebar")
                controls.click_word(f, "Edit", min_x=300)
                f.text("EDIT_B_PENDING")
                f.expect_text("EDIT_B_PENDING", "Second chat opens its own message editor")
                f.shot("b-editing")

                controls.click_word(f, "EDITORA", max_x=240)
                observed = f.expect_text(
                    "EDIT_A_PENDING",
                    "First chat keeps its unsaved editor after visiting another chat",
                )
                f.check(
                    "First chat does not show the second chat edit",
                    "EDIT_B_PENDING" not in observed,
                    observed,
                )
                f.shot("a-still-editing")

                controls.click_word(f, "EDITORB", max_x=240)
                f.expect_text(
                    "EDIT_B_PENDING",
                    "Second chat keeps its own unsaved editor after returning",
                )
                controls.click_word(f, "Cancel", min_x=300)
                state.wait(
                    lambda: "EDIT_B_PENDING" not in f.ocr(),
                    "Cancelling the second chat edit did not restore its message",
                )
                f.expect_text("UBORIGINAL", "Second chat shows its original message again")
                f.shot("b-cancelled")

                controls.click_word(f, "EDITORA", max_x=240)
                f.expect_text(
                    "EDIT_A_PENDING",
                    "Cancelling one chat editor leaves the other chat editor open",
                )
                controls.click_word(f, "Cancel", min_x=300)
                state.wait(
                    lambda: "EDIT_A_PENDING" not in f.ocr(),
                    "Cancelling the first chat edit did not restore its message",
                )
                observed = f.expect_text(
                    "UAORIGINAL", "First chat shows its original message again"
                )
                f.check(
                    "Both chats show one pane and their saved messages after cancel",
                    observed.casefold().count("ask anything") <= 2,
                    observed,
                )
                f.shot("a-cancelled")
                saved = {key: path.read_text() for key, path in paths.items()}
                f.check(
                    "Cancelling edits saves neither pending edit",
                    all(
                        "EDIT_A_PENDING" not in text and "EDIT_B_PENDING" not in text
                        for text in saved.values()
                    )
                    and "UAORIGINAL" in saved["edit-a"]
                    and "UBORIGINAL" in saved["edit-b"],
                    saved,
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
