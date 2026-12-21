#!/usr/bin/env python3
"""Focused unit tests for the parity checklist and release gate."""
from __future__ import annotations

import contextlib
import importlib.util
import io
import json
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).with_name("release-gate.py")
spec = importlib.util.spec_from_file_location("release_gate", SCRIPT)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


def row(number=1, name="Unit A", kind="feature", state="implemented in part", gates=None, evidence="`rust/MAP.md`"):
    if gates is None:
        gates = ["[ ]", "[ ]", "[ ]", "[ ]", "[ ]", "[ ]"]
    cells = [
        str(number),
        name,
        kind,
        "1",
        "runtime",
        state,
        *gates,
        "Finish work" if state != "complete" else "Keep checks green",
        evidence,
    ]
    return "| " + " | ".join(cells) + " |"


def checklist_text(rows, overall_state="open"):
    header = "| # | Unit | Kind | Phase | Workstream | State | Impl | Test | Persist | Visual | Lang | OS | Next work | Evidence |"
    separator = "| " + " | ".join(["---"] * 14) + " |"
    overall = row(
        number=99,
        name="Complete parity",
        kind="overall",
        state=overall_state,
        gates=["[x]"] * 6 if overall_state == "complete" else ["[ ]"] * 6,
    )
    return "\n".join([header, separator, *rows, overall]) + "\n"


class ReleaseGateTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        (self.root / "rust").mkdir()
        (self.root / "rust/MAP.md").write_text(
            "| Unit | State |\n| --- | --- |\n| Unit A | implemented in part |\n| Complete parity | open |\n"
        )
        self.checklist = self.root / "rust/parity-checklist.md"
        self.checklist.write_text(checklist_text([row()]))

    def tearDown(self):
        self.temp.cleanup()

    def test_valid_checklist_and_map_sync(self):
        rows = gate.parse_checklist(self.checklist)
        units = gate.map_units(self.root / "rust/MAP.md")
        self.assertEqual(gate.validate_checklist(rows, units, self.root), [])
        summary = gate.summarize(rows)
        self.assertEqual(summary["features_total"], 1)
        self.assertEqual(summary["features_complete"], 0)

    def test_missing_and_extra_units_are_errors(self):
        self.checklist.write_text(checklist_text([row(name="Unit B")]))
        rows = gate.parse_checklist(self.checklist)
        units = gate.map_units(self.root / "rust/MAP.md")
        errors = gate.validate_checklist(rows, units, self.root)
        self.assertTrue(any("missing from checklist" in error for error in errors))
        self.assertTrue(any("missing from MAP" in error for error in errors))

    def test_missing_evidence_path_is_an_error(self):
        self.checklist.write_text(checklist_text([row(evidence="`rust/not-there.md`")]))
        rows = gate.parse_checklist(self.checklist)
        units = gate.map_units(self.root / "rust/MAP.md")
        errors = gate.validate_checklist(rows, units, self.root)
        self.assertTrue(any("evidence path missing" in error for error in errors))

    def test_checklist_state_must_match_map_state(self):
        self.checklist.write_text(checklist_text([row(state="complete", gates=["[x]"] * 6)]))
        rows = gate.parse_checklist(self.checklist)
        units = gate.map_units(self.root / "rust/MAP.md")
        errors = gate.validate_checklist(rows, units, self.root)
        self.assertTrue(any("differs from MAP state" in error for error in errors))
        self.assertTrue(any("overall state" in error for error in errors))
        self.checklist.write_text(
            checklist_text([row(state="complete", gates=["[x]"] * 6)], overall_state="complete")
        )
        rows = gate.parse_checklist(self.checklist)
        errors = gate.validate_checklist(rows, units, self.root)
        self.assertTrue(any("differs from MAP state" in error for error in errors))
        self.assertFalse(any("overall state" in error for error in errors))

    def test_complete_feature_closes_overall(self):
        self.checklist.write_text(checklist_text([row(state="complete", gates=["[x]"] * 6)]))
        rows = gate.parse_checklist(self.checklist)
        self.assertEqual(gate.checklist_release_errors(rows), [])
        self.assertTrue(gate.summarize(rows)["overall_complete"])
        self.checklist.write_text(
            checklist_text([row(state="complete", gates=["[x]", "[x]", "[x]", "[x]", "[x]", "[-]"])])
        )
        rows = gate.parse_checklist(self.checklist)
        self.assertEqual(gate.checklist_release_errors(rows), [])
        self.assertTrue(gate.summarize(rows)["overall_complete"])

    def test_manifest_rejects_drift_and_stale_reports(self):
        binary = self.root / "scoria"
        binary.write_bytes(b"pinned")
        pinned = gate.sha256(binary)
        report_dir = self.root / "rust/visual/helpers-smoke"
        report_dir.mkdir(parents=True)
        report = report_dir / "report.json"
        report.write_text(json.dumps({"binary_sha256": pinned}))
        manifest = {
            "schema": 1,
            "complete": True,
            "pinned_binary": {"path": "scoria", "sha256": pinned},
            "fixtures": [],
            "commands": [
                {
                    "name": name,
                    "exit": 0,
                    "binary_before": pinned,
                    "binary_after": pinned,
                    "reports": [{"path": "rust/visual/helpers-smoke/report.json", "binary_sha256": [pinned]}],
                }
                for name in ["rust-fmt", "rust-clippy", "rust-test", "build"]
            ],
        }
        self.assertEqual(gate.verify_manifest(manifest, pinned, self.root), [])
        report.write_text(json.dumps({"binary_sha256": "0" * 64}))
        errors = gate.verify_manifest(manifest, pinned, self.root)
        self.assertTrue(any("non-pinned binary hash" in error or "hash list changed" in error for error in errors))
        report.write_text(json.dumps({"binary_sha256": pinned}))
        manifest["commands"][0]["binary_after"] = "1" * 64
        errors = gate.verify_manifest(manifest, pinned, self.root)
        self.assertTrue(any("changed during step" in error for error in errors))
        manifest["commands"][0]["binary_after"] = pinned
        self.assertEqual(gate.verify_manifest(manifest, "2" * 64, self.root), ["pinned binary hash differs from manifest"])

    def test_complete_manifest_requires_all_smoke_scripts(self):
        binary = self.root / "scoria"
        binary.write_bytes(b"pinned")
        pinned = gate.sha256(binary)
        scripts = self.root / "rust/scripts"
        scripts.mkdir()
        (scripts / "smoke-native-a.py").write_text("")
        manifest = {
            "schema": 1,
            "complete": True,
            "pinned_binary": {"path": "scoria", "sha256": pinned},
            "fixtures": [],
            "commands": [
                {
                    "name": name,
                    "exit": 0,
                    "binary_before": pinned,
                    "binary_after": pinned,
                    "reports": [],
                }
                for name in ["rust-fmt", "rust-clippy", "rust-test", "build"]
            ],
        }
        errors = gate.verify_manifest(manifest, pinned, self.root)
        self.assertTrue(any("smoke script missing" in error for error in errors))
        manifest["commands"].append(
            {
                "name": "smoke-native-a.py",
                "exit": 0,
                "binary_before": pinned,
                "binary_after": pinned,
                "reports": [],
            }
        )
        errors = gate.verify_manifest(manifest, pinned, self.root)
        self.assertTrue(any("smoke suite recorded no report" in error for error in errors))

    def test_run_mode_pins_binary_and_requires_allow_incomplete(self):
        scripts = self.root / "rust/scripts"
        scripts.mkdir()
        (scripts / "smoke-native-helpers.py").write_text(
            "import hashlib,json,os\n"
            "from pathlib import Path\n"
            "binary=Path(os.environ['SCORIA_HELPERS_BINARY'])\n"
            "report=Path('rust/visual/helpers-smoke/report.json')\n"
            "report.parent.mkdir(parents=True,exist_ok=True)\n"
            "report.write_text(json.dumps({'binary_sha256':hashlib.sha256(binary.read_bytes()).hexdigest()}))\n"
        )
        binary = self.root / "fake-scoria"
        binary.write_bytes(b"pinned")
        output = self.root / "out"
        manifest = self.root / "custom" / "manifest.json"
        args = [
            "run",
            "--root",
            str(self.root),
            "--binary",
            str(binary),
            "--output",
            str(output),
            "--manifest",
            str(manifest),
            "--only",
            "helpers",
            "--skip-preflight",
        ]
        with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(gate.main([*args, "--allow-incomplete"]), 0)
            self.assertEqual(gate.main(args), 1)
        data = json.loads(manifest.read_text())
        self.assertTrue(data["partial"])
        pinned = gate.sha256(binary)
        self.assertEqual(data["pinned_binary"]["sha256"], pinned)
        self.assertEqual(data["commands"][0]["reports"][0]["binary_sha256"], [pinned])
        self.assertEqual(gate.verify_manifest(data, pinned, self.root), [])

    def test_report_hash_scan_recurses(self):
        report = self.root / "report.json"
        value = {"binary_sha256": "a" * 64, "nested": [{"binary_sha256": "b" * 64}]}
        report.write_text(json.dumps(value))
        self.assertEqual(gate.report_hashes(report), ["a" * 64, "b" * 64])

    def test_manual_suites_are_excluded_from_automatic_run(self):
        scripts = self.root / "rust/scripts"
        scripts.mkdir()
        (scripts / "smoke-native-a.py").write_text("")
        (scripts / "smoke-native-package.py").write_text("")
        self.assertEqual([p.name for p in gate.automated_smokes(self.root)], ["smoke-native-a.py"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
