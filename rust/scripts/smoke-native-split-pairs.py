#!/usr/bin/env python3
"""Physical proof: saved split pairs group in the sidebar, restore on select, and unpair."""
import importlib.util
import json
import re
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location(
    "controls", Path(__file__).with_name("smoke-native-controls.py")
)
controls = importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)
state = controls.state


def has_split_view(text):
    compact = re.sub(r"[^a-z0-9]", "", text.casefold())
    return bool(re.search(r"sp[il1]{1,2}tview", compact))


def main():
    output = ROOT / "rust/visual/native/split-pairs-smoke"
    output.mkdir(parents=True, exist_ok=True)
    report = {"checks": [], "error": None}
    try:
        with state.capture.NativeCapture(
            ROOT / "rust/app/target/debug/scoria", output, software=True
        ) as ui:
            report["binary_sha256"] = ui.binary_sha256
            profile = ui.temporary / "split-pairs-profile"
            (profile / "store/chats").mkdir(parents=True)
            project = ui.temporary / "split-pairs-project"
            project.mkdir()
            (profile / "store/native-preferences.json").write_text(
                json.dumps(
                    {
                        "nativeWorkspaceMode": "chat",
                        "provider": "custom",
                        "model": "pairs-fixture",
                        "workspace": str(project),
                        "language": "en",
                        "nativeSplitPairs": [
                            {"left": "pair-a", "right": "pair-b", "ratio": 0.62},
                            {"left": "ghost-a", "right": "ghost-b", "ratio": 0.5},
                        ],
                    }
                )
            )
            chats = []
            for chat_id, title, message in [
                ("pair-a", "PairA", "PAIRA_VIEW"),
                ("pair-b", "PairB", "PAIRB_VIEW"),
                ("pair-fork", "PairFork", "PAIRFORK_VIEW"),
            ]:
                record = {
                    "id": chat_id,
                    "title": title,
                    "kind": "chat",
                    "folder": str(project),
                    "model": "pairs-fixture",
                    "nativeProvider": "custom",
                    "created": 0,
                    "updated": {"pair-a": 10, "pair-b": 20, "pair-fork": 5}[chat_id],
                }
                if chat_id == "pair-fork":
                    record["fork"] = "pair-a"
                chats.append(record)
                (profile / f"store/chats/{chat_id}.json").write_text(
                    json.dumps(
                        {
                            "version": 1,
                            "messages": [
                                {"role": "user", "text": message, "content": message},
                                {
                                    "role": "assistant",
                                    "text": f"{message}_REPLY",
                                    "content": f"{message}_REPLY",
                                },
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
            f = state.Flow(ui, report, "split-pairs").start("empty", profile)
            try:
                deadline = time.monotonic() + 25
                observed = ""
                while time.monotonic() < deadline:
                    observed = f.ocr()
                    if has_split_view(observed):
                        f.check("Saved split pair shows its sidebar group header", True)
                        break
                    time.sleep(.3)
                else:
                    raise AssertionError(
                        f"Saved split pair shows its sidebar group header: OCR={observed!r}"
                    )
                state.wait(
                    lambda: state.read(
                        profile / "store/native-preferences.json"
                    ).get("nativeSplitPairs")
                    == [{"left": "pair-a", "right": "pair-b", "ratio": 0.62}],
                    "Missing chats were not pruned from saved pairs",
                )
                f.check(
                    "Saved pairs whose chats are missing are pruned and persisted",
                    state.read(profile / "store/native-preferences.json").get(
                        "nativeSplitPairs"
                    )
                    == [{"left": "pair-a", "right": "pair-b", "ratio": 0.62}],
                )
                f.check(
                    "Pair group contains the paired chats and their fork branch",
                    "PairA" in observed
                    and "PairB" in observed
                    and "PairFork" in observed,
                    observed,
                )
                f.shot("pair-group")
                controls.click_word(f, "PairB", max_x=240)
                f.expect_text("PAIRA_VIEW", "Selecting a paired chat opens the primary")
                observed = f.expect_text(
                    "PAIRB_VIEW", "Selecting a paired chat opens the secondary"
                )
                f.check(
                    "Both paired conversations are visible together",
                    "PAIRA_VIEW" in observed and "PAIRB_VIEW" in observed,
                    observed,
                )
                prefs = state.read(profile / "store/native-preferences.json")
                pairs = prefs.get("nativeSplitPairs", [])
                f.check(
                    "Restoring the pair keeps its saved order and ratio",
                    pairs
                    == [{"left": "pair-a", "right": "pair-b", "ratio": 0.62}],
                    pairs,
                )
                f.shot("pair-restored")
                # Selecting a fork inside the pair branch closes the split but keeps the pair.
                controls.click_word(f, "PairFork", max_x=240)
                observed = f.expect_text(
                    "PAIRFORK_VIEW", "A fork row in the pair branch opens single"
                )
                f.check(
                    "Unpaired pair-branch selection closes the split without forgetting the pair",
                    has_split_view(observed)
                    and observed.casefold().count("ask anything") <= 2
                    and state.read(profile / "store/native-preferences.json").get(
                        "nativeSplitPairs"
                    )
                    == [{"left": "pair-a", "right": "pair-b", "ratio": 0.62}],
                    observed,
                )
                f.shot("pair-branch-single")
                controls.click_word(f, "PairB", max_x=240)
                observed = f.expect_text(
                    "PAIRB_VIEW", "Selecting the saved pair again restores its panes"
                )
                f.check(
                    "Restoring after a branch selection reopens both paired chats",
                    "PAIRA_VIEW" in observed and "PAIRB_VIEW" in observed,
                    observed,
                )
                split_y = controls.word_point(f, "Split", max_x=240)[1]
                f.click(208, split_y)
                state.wait(
                    lambda: not state.read(profile / "store/native-preferences.json").get(
                        "nativeSplitPairs"
                    ),
                    "Unpair did not remove the saved pair",
                )
                observed = f.expect_text(
                    "PAIRA_VIEW", "Unpair closes the pair view and keeps the primary chat"
                )
                f.check(
                    "Unpair groups the chats apart and closes the second pane",
                    not has_split_view(observed)
                    and observed.casefold().count("ask anything") <= 2,
                    observed,
                )
                f.shot("pair-unpaired")
                controls.click_word(f, "PairB", max_x=240)
                observed = f.expect_text(
                    "PAIRB_VIEW", "An unpaired chat opens normally from the sidebar"
                )
                f.check(
                    "Unpaired selection opens one pane with the chosen chat",
                    observed.casefold().count("ask anything") <= 2
                    and "PAIRB_VIEW" in observed,
                    observed,
                )
                f.shot("pair-single-chat")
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
