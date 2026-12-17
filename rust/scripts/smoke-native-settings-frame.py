#!/usr/bin/env python3
"""Exercise the shared settings close control on an owned software display."""
import importlib.util
import json
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("settings_state", Path(__file__).with_name("smoke-native-state.py"))
state = importlib.util.module_from_spec(spec)
spec.loader.exec_module(state)


def main():
    output = ROOT / "rust/visual/native/settings-frame-controls"
    output.mkdir(parents=True, exist_ok=True)
    report = {"checks": [], "error": None}
    binary = Path(os.environ.get("SCORIA_SETTINGS_BINARY", ROOT / "rust/app/target/debug/scoria"))
    try:
        with state.capture.NativeCapture(binary, output, software=True) as ui:
            report["binary_sha256"] = ui.binary_sha256
            flow = state.Flow(ui, report, "settings-frame").start("settings-general")
            try:
                flow.expect_text("Auto-compaction", "Settings panel is painted")
                flow.keys("Down")
                flow.expect_text("Ask anything", "Down selects the next settings tab")
                flow.keys("Up")
                flow.expect_text("Auto-compaction", "Up returns to the previous settings tab")
                flow.keys("shift+Tab", "Tab", "Down")
                flow.expect_text("Ask anything", "Reverse Tab wraps inside the modal and returns to its selected tab")
                flow.keys("Up")
                flow.expect_text("Auto-compaction", "Roving tab focus survives the modal wrap")
                flow.shot("open")
                flow.click(996, 134)
                flow.check("The Source-positioned close button closes the panel", "Auto-compaction" not in flow.ocr("mouse-closed"))
                flow.keys("ctrl+comma")
                flow.expect_text("Auto-compaction", "Settings shortcut reopens the panel")
                flow.keys("Tab", "Return")
                flow.check("The first tab stop closes the panel with Enter", "Auto-compaction" not in flow.ocr("keyboard-closed"))
                flow.keys("ctrl+comma")
                flow.expect_text("Auto-compaction", "Settings reopens after keyboard dismissal")
                flow.keys("Escape")
                flow.check("Escape dismisses settings", "Auto-compaction" not in flow.ocr("escape-closed"))
                flow.keys("ctrl+q")
                state.wait(lambda: flow.process.poll() is not None, "Owned application did not quit")
                flow.check("Owned application exits after panel interactions", flow.process.returncode == 0)
            finally:
                flow.close()
    except BaseException as error:
        report["error"] = str(error)
        raise
    finally:
        (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
