#!/usr/bin/env python3
"""Physical proof: Settings → Memory reads and writes the shared memory store."""
import importlib.util
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "memory_controls", Path(__file__).with_name("smoke-native-controls.py")
)
controls = importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)
state = controls.state


def main():
    output = ROOT / "rust/visual/native/memory-settings-smoke"
    output.mkdir(parents=True, exist_ok=True)
    report = {"checks": [], "error": None}
    try:
        with state.capture.NativeCapture(
            ROOT / "rust/app/target/debug/scoria", output, software=True
        ) as ui:
            report["binary_sha256"] = ui.binary_sha256
            profile = ui.temporary / "memory-profile"
            (profile / "store").mkdir(parents=True)
            prefs_path = profile / "store/native-preferences.json"
            prefs_path.write_text(
                json.dumps(
                    {
                        "language": "en",
                        "nativeWorkspaceMode": "chat",
                        "memory": False,
                        "memories": ["LEGACY_PREFS_SENTINEL"],
                    }
                )
            )
            store_path = profile / "store/memory.json"
            store = lambda: state.read(store_path, {})
            store_path.write_text(
                json.dumps(
                    {
                        "version": 1,
                        "on": True,
                        "next": 2,
                        "items": [
                            {
                                "id": "m1",
                                "text": "STORE_MEMORY_SENTINEL",
                                "at": 0,
                                "by": "user",
                            }
                        ],
                    }
                )
            )
            f = state.Flow(ui, report, "memory").start("settings-memory", profile)
            try:
                observed = f.expect_text(
                    "STORE_MEMORY_SENTINEL",
                    "Settings → Memory lists records from the shared memory store",
                )
                f.check(
                    "Settings → Memory ignores legacy preference records",
                    "LEGACY_PREFS_SENTINEL" not in observed
                    and "Remember across chats" in observed
                    and "Delete all memory" in observed,
                    observed,
                )
                state.wait(
                    lambda: state.read(prefs_path).get("memories") == []
                    and state.read(prefs_path).get("memory") is True,
                    "Migrated legacy memory fields were not cleared from preferences",
                )
                f.check(
                    "Legacy preference memory copy is cleared when the store exists",
                    True,
                    state.read(prefs_path),
                )
                f.shot("store-record")
                f.click(978, 209)
                state.wait(
                    lambda: store().get("on") is False,
                    "Memory switch did not write store on=false",
                )
                f.check("Memory switch off writes the shared memory store", True)
                f.shot("store-off")
                f.click(978, 209)
                state.wait(
                    lambda: store().get("on") is True,
                    "Memory switch did not write store on=true",
                )
                prefs = state.read(prefs_path)
                f.check(
                    "Memory switch writes store, not legacy preferences",
                    prefs.get("memory") is True
                    and prefs.get("memories") == []
                    and store().get("on") is True,
                    {"prefs": prefs, "store": store()},
                )
                f.shot("store-on")
                f.click(520, 327)
                f.keys("ctrl+a")
                f.text("EDITED_MEMORY_SENTINEL")
                state.wait(
                    lambda: store().get("items", [{}])[0].get("text")
                    == "EDITED_MEMORY_SENTINEL",
                    "Inline memory edit did not update the record by id",
                )
                f.keys("Return")
                state.wait(
                    lambda: "EDITED_MEMORY_SENTINEL" in f.ocr(),
                    "Committed inline memory edit is not shown",
                )
                record = store()["items"][0]
                f.check(
                    "Inline record edit keeps id and updates the store",
                    record.get("id") == "m1"
                    and record.get("text") == "EDITED_MEMORY_SENTINEL"
                    and record.get("by") == "user",
                    record,
                )
                f.shot("store-edited")
                f.click(700, 383)
                f.text("ADDED_MEMORY_SENTINEL")
                f.keys("Return")
                state.wait(
                    lambda: len(store().get("items", [])) == 2,
                    "Adding a memory record did not update the store",
                )
                added = store()["items"][1]
                f.check(
                    "Add record writes the store and clears the input",
                    added.get("id") == "m2"
                    and added.get("text") == "ADDED_MEMORY_SENTINEL"
                    and added.get("by") == "user",
                    added,
                )
                f.expect_text(
                    "ADDED_MEMORY_SENTINEL",
                    "Added memory record appears in Settings",
                )
                f.shot("store-added")
                f.click(980, 381)
                state.wait(
                    lambda: [item.get("id") for item in store().get("items", [])]
                    == ["m1"],
                    "Removing a record by id did not update the store",
                )
                f.check(
                    "Remove record deletes by stable id and keeps the first record",
                    store()["items"][0]["text"] == "EDITED_MEMORY_SENTINEL",
                    store()["items"],
                )
                f.shot("store-removed")
                f.click(731, 463)
                f.expect_text(
                    "Delete everything Scoria remembers?",
                    "Clear memory asks for confirmation",
                )
                f.shot("store-clear-confirm")
                controls.click_word(f, "Keep")
                f.check(
                    "Clear cancel keeps saved records",
                    [item.get("id") for item in store().get("items", [])] == ["m1"],
                    store()["items"],
                )
                f.click(731, 463)
                f.expect_text(
                    "Delete everything Scoria remembers?",
                    "Clear memory confirms again",
                )
                keep = controls.word_point(f, "Keep")
                f.click(keep[0] - 66, keep[1])
                state.wait(
                    lambda: store().get("items") == [],
                    "Confirming clear did not empty the store",
                )
                f.check(
                    "Confirm clear empties records and keeps next id",
                    store().get("on") is True and store().get("next") == 3,
                    store(),
                )
                f.shot("store-cleared")
            finally:
                f.close()
            legacy = ui.temporary / "legacy-memory-profile"
            (legacy / "store").mkdir(parents=True)
            legacy_prefs_path = legacy / "store/native-preferences.json"
            legacy_prefs_path.write_text(
                json.dumps(
                    {
                        "language": "en",
                        "nativeWorkspaceMode": "chat",
                        "memory": True,
                        "memories": ["LEGACY_ONLY_SENTINEL"],
                    }
                )
            )
            legacy_store_path = legacy / "store/memory.json"
            f = state.Flow(ui, report, "migration").start(
                "settings-memory", legacy
            )
            try:
                f.expect_text(
                    "LEGACY_ONLY_SENTINEL",
                    "Legacy records migrate when the memory store is missing",
                )
                state.wait(
                    lambda: state.read(legacy_store_path, {})
                    .get("items", [{}])[0]
                    .get("text")
                    == "LEGACY_ONLY_SENTINEL",
                    "Migrated legacy record was not written to the memory store",
                )
                state.wait(
                    lambda: state.read(legacy_prefs_path).get("memories") == []
                    and state.read(legacy_prefs_path).get("memory") is True,
                    "Legacy preference fields were not cleared after migration",
                )
                f.check(
                    "Missing store migration creates store and clears legacy fields",
                    True,
                    {
                        "prefs": state.read(legacy_prefs_path),
                        "store": state.read(legacy_store_path),
                    },
                )
                f.click(520, 327)
                f.keys("ctrl+a")
                f.keys("BackSpace")
                f.keys("Return")
                state.wait(
                    lambda: state.read(legacy_store_path, {}).get("items") == [],
                    "Emptying an edited record did not remove it on commit",
                )
                f.expect_text(
                    "Nothing here yet",
                    "Removed edited record leaves the empty memory list",
                )
                f.check(
                    "Empty edited record is removed on blur/Enter",
                    state.read(legacy_prefs_path).get("memories") == [],
                )
                f.shot("legacy-record-removed")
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
