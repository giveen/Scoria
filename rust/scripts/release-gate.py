#!/usr/bin/env python3
"""Parity checklist validator and single-binary GPUI release gate.

Modes:
  check   Validate checklist structure, MAP sync and evidence paths. Exit 1 only on
          structural errors (incomplete units are reported, not fatal).
  run     Pin one debug binary, run preflight checks and smoke scripts, check that
          the binary hash never changes, verify produced report hashes and write a
          manifest. Use --only for development (manifest is marked partial).
  verify  Verify a manifest as a release gate: checklist complete, all mandatory
          suites passed, one pinned binary hash, matching report hashes.

This file is intentionally stdlib-only so it runs in CI without extra packages.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CHECKLIST = ROOT / "rust/parity-checklist.md"
MAP = ROOT / "rust/MAP.md"
GATES = ["impl", "test", "persist", "visual", "lang", "os"]
GATE_COLUMNS = {"impl": "Impl", "test": "Test", "persist": "Persist", "visual": "Visual", "lang": "Lang", "os": "OS"}
CHECK_VALUES = {"[ ]", "[x]", "[-]"}
KINDS = {"support", "feature", "overall"}
SUPPORT_DONE = {"reference captured", "recorded", "implemented and tested"}
MANDATORY_COMMANDS = ["rust-fmt", "rust-clippy", "rust-test", "build"]
# Manual suites need an external artifact or platform service and are not part of the
# automatic single-binary run. They stay documented in rust/README.md.
MANUAL_SMOKES = {
    "smoke-native-package.py": "needs a release archive argument from package-native.py",
    "smoke-native-wayland-size.py": "needs an owned nested Wayland compositor and --output",
}
# Scripts that honor a binary path from the environment. These names come from the
# existing smoke scripts; scripts not listed here always test the default debug binary.
SMOKE_BINARY_ENV = {
    "smoke-native-antigravity-card.py": "SCORIA_AGY_BINARY",
    "smoke-native-antigravity.py": "SCORIA_AGY_BINARY",
    "smoke-native-approval.py": "SCORIA_COMMAND_BINARY",
    "smoke-native-ask.py": "SCORIA_ASK_BINARY",
    "smoke-native-command-server.py": "SCORIA_SERVER_BINARY",
    "smoke-native-commands.py": "SCORIA_COMMAND_BINARY",
    "smoke-native-copilot-auth.py": "SCORIA_COPILOT_BINARY",
    "smoke-native-copilot-card.py": "SCORIA_COPILOT_BINARY",
    "smoke-native-forks.py": "SCORIA_FORK_BINARY",
    "smoke-native-header.py": "SCORIA_HEADER_BINARY",
    "smoke-native-helpers.py": "SCORIA_HELPERS_BINARY",
    "smoke-native-mcp-cards.py": "SCORIA_MCP_BINARY",
    "smoke-native-mcp-manager.py": "SCORIA_MCP_BINARY",
    "smoke-native-mcp-settings.py": "SCORIA_MCP_BINARY",
    "smoke-native-message-edit.py": "SCORIA_MENU_BINARY",
    "smoke-native-message-exports.py": "SCORIA_MENU_BINARY",
    "smoke-native-message-typography.py": "SCORIA_TYPOGRAPHY_BINARY",
    "smoke-native-passwords.py": "SCORIA_MENU_BINARY",
    "smoke-native-permissions.py": "SCORIA_COMMAND_BINARY",
    "smoke-native-photo.py": "SCORIA_PHOTO_BINARY",
    "smoke-native-plan.py": "SCORIA_PLAN_BINARY",
    "smoke-native-rule-compaction.py": "SCORIA_COMPACTION_BINARY",
    "smoke-native-rules-authoring.py": "SCORIA_RULES_AUTHORING_BINARY",
    "smoke-native-rules-editor.py": "SCORIA_RULES_EDITOR_BINARY",
    "smoke-native-rules-gestures.py": "SCORIA_RULES_GESTURE_BINARY",
    "smoke-native-rules.py": "SCORIA_RULES_BINARY",
    "smoke-native-served.py": "SCORIA_SERVED_BINARY",
    "smoke-native-settings-frame.py": "SCORIA_SETTINGS_BINARY",
    "smoke-native-settings-scroll.py": "SCORIA_SCROLL_BINARY",
    "smoke-native-size-media.py": "SCORIA_SIZE_BINARY",
    "smoke-native-size-quick.py": "SCORIA_SIZE_BINARY",
    "smoke-native-size-split.py": "SCORIA_SIZE_BINARY",
    "smoke-native-size.py": "SCORIA_SIZE_BINARY",
}


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def map_units(path: Path = MAP) -> dict[str, str]:
    units = {}
    for line in path.read_text().splitlines():
        if not line.startswith("| "):
            continue
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) < 2 or cells[0] in ("Unit", "---"):
            continue
        if set(cells[0]) <= {"-"}:
            continue
        units[cells[0]] = cells[1]
    return units


def parse_checklist(path: Path = CHECKLIST) -> list[dict]:
    lines = path.read_text().splitlines()
    header = None
    for index, line in enumerate(lines):
        if line.startswith("| # | Unit |"):
            header = index
            break
    if header is None:
        raise ValueError("checklist table header not found")
    columns = [cell.strip() for cell in lines[header].strip().strip("|").split("|")]
    required = ["#", "Unit", "Kind", "Phase", "Workstream", "State", *[GATE_COLUMNS[g] for g in GATES], "Next work", "Evidence"]
    if columns != required:
        raise ValueError(f"checklist columns differ from contract: {columns!r}")
    rows = []
    for line in lines[header + 2 :]:
        if not line.startswith("|"):
            break
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if len(cells) != len(columns):
            raise ValueError(f"checklist row has {len(cells)} columns, expected {len(columns)}: {line[:80]}")
        row = dict(zip(columns, cells))
        rows.append(row)
    return rows


def evidence_paths(value: str) -> list[str]:
    return re.findall(r"`([^`]+)`", value)


def validate_checklist(rows: list[dict], units: dict[str, str], root: Path = ROOT) -> list[str]:
    errors = []
    names = [row["Unit"] for row in rows]
    if len(names) != len(set(names)):
        errors.append("checklist has duplicate unit names")
    missing = [unit for unit in units if unit not in set(names)]
    extra = [name for name in names if name not in units]
    if missing:
        errors.append("MAP units missing from checklist: " + ", ".join(missing))
    if extra:
        errors.append("checklist units missing from MAP: " + ", ".join(extra))
    rows_gates = [GATE_COLUMNS[g] for g in GATES]
    for row in rows:
        name = row["Unit"]
        expected_state = units.get(name)
        if expected_state is not None and row["State"] != expected_state:
            errors.append(
                f"{name}: checklist state {row['State']!r} differs from MAP state {expected_state!r}"
            )
        if row["Kind"] not in KINDS:
            errors.append(f"{name}: invalid kind {row['Kind']!r}")
        if not row["Phase"].isdigit() or not 0 <= int(row["Phase"]) <= 5:
            errors.append(f"{name}: invalid phase {row['Phase']!r}")
        if not row["Workstream"]:
            errors.append(f"{name}: empty workstream")
        for gate in rows_gates:
            if row[gate] not in CHECK_VALUES:
                errors.append(f"{name}: invalid {gate} mark {row[gate]!r}")
        if not row["Next work"]:
            errors.append(f"{name}: empty next work")
        paths = evidence_paths(row["Evidence"])
        if not paths:
            errors.append(f"{name}: no evidence paths")
        for path in paths:
            if not (root / path).exists():
                errors.append(f"{name}: evidence path missing: {path}")
        if row["Kind"] == "support" and row["State"] not in SUPPORT_DONE:
            errors.append(f"{name}: support row state should be one of {sorted(SUPPORT_DONE)}")
    overall_rows = [row for row in rows if row["Kind"] == "overall"]
    if len(overall_rows) != 1:
        errors.append(f"checklist needs exactly one overall row, found {len(overall_rows)}")
    else:
        overall = overall_rows[0]
        expected_state = "complete" if summarize(rows)["overall_complete"] else "open"
        if overall["State"] != expected_state:
            errors.append(
                f"{overall['Unit']}: overall state {overall['State']!r} should be {expected_state!r}"
            )
        marks = [overall[GATE_COLUMNS[g]] for g in GATES]
        if expected_state == "complete" and any(mark != "[x]" for mark in marks):
            errors.append(f"{overall['Unit']}: complete overall row must have all gates [x]")
        if expected_state == "open" and any(mark == "[x]" for mark in marks):
            errors.append(f"{overall['Unit']}: open overall row cannot have checked gates")
    return errors


def summarize(rows: list[dict]) -> dict:
    features = [row for row in rows if row["Kind"] == "feature"]
    support = [row for row in rows if row["Kind"] == "support"]
    overall = [row for row in rows if row["Kind"] == "overall"]

    def open_gates(row: dict) -> list[str]:
        return [g for g in GATES if row[GATE_COLUMNS[g]] == "[ ]"]

    completed = [row for row in features if not open_gates(row) and row["State"] == "complete"]
    complete = [row["Unit"] for row in completed]
    completed_units = set(complete)
    incomplete = [
        {
            "unit": row["Unit"],
            "state": row["State"],
            "phase": row["Phase"],
            "open_gates": open_gates(row),
        }
        for row in features
        if row["Unit"] not in completed_units
    ]
    return {
        "features_total": len(features),
        "features_complete": len(complete),
        "features_incomplete": len(incomplete),
        "complete_units": complete,
        "incomplete": incomplete,
        "support": len(support),
        "overall_rows": len(overall),
        "overall_complete": len(incomplete) == 0 and len(features) > 0,
    }


def checklist_release_errors(rows: list[dict]) -> list[str]:
    errors = []
    for row in rows:
        if row["Kind"] != "feature":
            continue
        open_gates = [g for g in GATES if row[GATE_COLUMNS[g]] == "[ ]"]
        if open_gates:
            errors.append(f"{row['Unit']}: open gates: {', '.join(open_gates)}")
        if row["State"] != "complete":
            errors.append(f"{row['Unit']}: state is {row['State']!r}, expected 'complete'")
    return errors


def binary_hashes(value) -> list[str]:
    found = []
    if isinstance(value, dict):
        for key, item in value.items():
            if key == "binary_sha256" and isinstance(item, str) and re.fullmatch(r"[0-9a-f]{64}", item):
                found.append(item)
            else:
                found.extend(binary_hashes(item))
    elif isinstance(value, list):
        for item in value:
            found.extend(binary_hashes(item))
    return found


def report_hashes(path: Path) -> list[str]:
    try:
        data = json.loads(path.read_text())
    except (OSError, ValueError):
        return []
    return sorted(set(binary_hashes(data)))


def visual_snapshot(root: Path = ROOT) -> dict[str, float]:
    base = root / "rust/visual"
    snapshot = {}
    if not base.exists():
        return snapshot
    for path in base.rglob("*.json"):
        try:
            snapshot[str(path.relative_to(root))] = path.stat().st_mtime_ns
        except OSError:
            pass
    return snapshot


def changed_reports(before: dict[str, float], after: dict[str, float], root: Path = ROOT) -> list[dict]:
    changed = []
    for relative, mtime in sorted(after.items()):
        if before.get(relative) == mtime:
            continue
        path = root / relative
        hashes = report_hashes(path)
        if hashes:
            changed.append({"path": relative, "binary_sha256": hashes})
    return changed


def fixture_hashes(root: Path = ROOT) -> list[dict]:
    base = root / "rust/app/target/debug/examples"
    fixtures = []
    if not base.exists():
        return fixtures
    for path in sorted(base.iterdir()):
        if path.is_file() and os.access(path, os.X_OK):
            fixtures.append({"path": str(path.relative_to(root)), "sha256": sha256(path)})
    return fixtures


def automated_smokes(root: Path = ROOT) -> list[Path]:
    return sorted(
        script
        for script in (root / "rust/scripts").glob("smoke-native-*.py")
        if script.name not in MANUAL_SMOKES
    )


def smoke_env(script: Path, binary: Path, root: Path) -> dict[str, str] | None:
    env = os.environ.copy()
    variable = SMOKE_BINARY_ENV.get(script.name)
    if variable:
        env[variable] = str(binary)
        return env
    standard = (root / "rust/app/target/debug/scoria").resolve()
    return env if binary.resolve() == standard else None


def verify_manifest(
    manifest: dict,
    pinned_hash: str | None,
    root: Path = ROOT,
    required_commands: list[str] | None = None,
) -> list[str]:
    errors = []
    if manifest.get("schema") != 1:
        errors.append("manifest schema must be 1")
    pinned = manifest.get("pinned_binary") or {}
    pinned_sha = pinned.get("sha256")
    if not isinstance(pinned_sha, str) or not re.fullmatch(r"[0-9a-f]{64}", pinned_sha):
        errors.append("manifest has no pinned binary sha256")
        pinned_sha = ""
    if pinned_hash and pinned_sha and pinned_hash != pinned_sha:
        errors.append("pinned binary hash differs from manifest")
    binary_path = pinned.get("path")
    if not isinstance(binary_path, str) or not binary_path:
        errors.append("manifest has no pinned binary path")
    elif not (root / binary_path).exists():
        errors.append(f"pinned binary is missing: {binary_path}")
    elif pinned_sha and sha256(root / binary_path) != pinned_sha:
        errors.append("pinned binary file hash changed since the recorded run")
    allowed = {pinned_sha} if pinned_sha else set()
    for fixture in manifest.get("fixtures") or []:
        fixture_sha = fixture.get("sha256")
        if isinstance(fixture_sha, str):
            allowed.add(fixture_sha)
        fixture_path = fixture.get("path")
        if isinstance(fixture_path, str) and not (root / fixture_path).exists():
            errors.append(f"recorded fixture is missing: {fixture_path}")
    commands = manifest.get("commands") or []
    if not isinstance(commands, list) or not commands:
        errors.append("manifest has no commands")
        commands = []
    names = [step.get("name") for step in commands if isinstance(step, dict)]
    if manifest.get("complete"):
        for name in required_commands or MANDATORY_COMMANDS:
            if name not in names:
                errors.append(f"required command missing from manifest: {name}")
        for script in automated_smokes(root):
            if script.name not in names:
                errors.append(f"smoke script missing from complete manifest: {script.name}")
    automatic_names = {script.name for script in automated_smokes(root)}
    for step in commands:
        name = step.get("name", "<unnamed>")
        if step.get("exit") != 0:
            errors.append(f"{name}: exited with {step.get('exit')}")
        if pinned_sha:
            if step.get("binary_before") != pinned_sha:
                errors.append(f"{name}: binary hash before step differs from pinned binary")
            if step.get("binary_after") != pinned_sha:
                errors.append(f"{name}: binary changed during step")
        if step.get("binary_before") != step.get("binary_after"):
            errors.append(f"{name}: binary drift recorded")
        reports = step.get("reports") or []
        if name in automatic_names and not reports:
            errors.append(f"{name}: smoke suite recorded no report")
        for report in reports:
            relative = report.get("path")
            hashes = report.get("binary_sha256") or []
            target = root / relative if isinstance(relative, str) else None
            if not hashes:
                errors.append(f"{name}: recorded report has no binary sha256: {relative}")
            current = []
            if target is None or not target.exists():
                errors.append(f"{name}: recorded report is missing: {relative}")
            else:
                current = report_hashes(target)
                if not current:
                    errors.append(f"{name}: report has no binary sha256: {relative}")
                elif sorted(set(current)) != sorted(set(hashes)):
                    errors.append(f"{name}: report hash list changed after recording: {relative}")
            for value in set(current) | set(hashes):
                if allowed and value not in allowed:
                    errors.append(f"{name}: report {relative} has non-pinned binary hash {value}")
    return errors


def run_command(name: str, command: list[str], binary: Path, root: Path, env: dict | None = None) -> dict:
    before_hash = sha256(binary) if binary.exists() else ""
    before_reports = visual_snapshot(root)
    started = time.time()
    print(f"[release-gate] {name}: {' '.join(command)}", flush=True)
    result = subprocess.run(command, cwd=root, env=env or os.environ.copy())
    after_reports = visual_snapshot(root)
    after_hash = sha256(binary) if binary.exists() else ""
    duration = round(time.time() - started, 3)
    step = {
        "name": name,
        "command": command,
        "exit": result.returncode,
        "binary_before": before_hash,
        "binary_after": after_hash,
        "duration_seconds": duration,
        "reports": changed_reports(before_reports, after_reports, root),
    }
    print(
        f"[release-gate] {name}: exit {result.returncode}, {duration}s, {len(step['reports'])} reports",
        flush=True,
    )
    return step


def run_gate(
    binary: Path,
    output: Path,
    only: str | None,
    skip_preflight: bool,
    allow_incomplete: bool,
    root: Path = ROOT,
    manifest_path: Path | None = None,
) -> int:
    rows = parse_checklist(root / "rust/parity-checklist.md")
    units = map_units(root / "rust/MAP.md")
    errors = validate_checklist(rows, units, root)
    if errors:
        for error in errors:
            print(f"[release-gate] checklist error: {error}", file=sys.stderr)
        return 2
    output.mkdir(parents=True, exist_ok=True)
    manifest_path = manifest_path or (output / "release-manifest.json")
    manifest_path.parent.mkdir(parents=True, exist_ok=True)
    standard = (root / "rust/app/target/debug/scoria").resolve()
    binary = binary.resolve()
    steps: list[dict] = []
    partial = only is not None or skip_preflight
    if not skip_preflight:
        if binary != standard:
            print(
                "[release-gate] build mode writes rust/app/target/debug/scoria; "
                "use the default --binary or pass --skip-preflight with --only",
                file=sys.stderr,
            )
            return 2
        preflight = [
            (
                "rust-fmt",
                ["cargo", "+1.100.1", "fmt", "--manifest-path", "rust/app/Cargo.toml", "--", "--check"],
            ),
            (
                "rust-clippy",
                ["bash", "rust/scripts/native.sh", "clippy", "--all-targets", "--", "-D", "warnings"],
            ),
            ("rust-test", ["bash", "rust/scripts/native.sh", "test"]),
            ("build", ["bash", "rust/scripts/native.sh", "build", "--bins", "--examples"]),
        ]
        for name, command in preflight:
            step = run_command(name, command, standard, root)
            steps.append(step)
            if step["exit"] != 0:
                break
        if not steps or steps[-1]["exit"] != 0 or steps[-1]["name"] != "build":
            manifest = {
                "schema": 1,
                "gate": "scoria-gpui-release",
                "complete": False,
                "partial": True,
                "pinned_binary": {"path": str(binary.relative_to(root)), "sha256": sha256(binary) if binary.exists() else ""},
                "fixtures": fixture_hashes(root),
                "commands": steps,
                "error": "preflight failed before smoke suites",
                "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            }
            manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
            return 1
    if not binary.exists():
        print(f"[release-gate] binary not found: {binary}", file=sys.stderr)
        return 2
    pinned_sha = sha256(binary)
    scripts = automated_smokes(root)
    if only:
        scripts = [script for script in scripts if only in script.name]
        if not scripts:
            manual = [name for name in MANUAL_SMOKES if only in name]
            hint = f" (manual suite: {', '.join(manual)})" if manual else ""
            print(f"[release-gate] no automatic smoke script matches {only!r}{hint}", file=sys.stderr)
            return 2
    environments = {script.name: smoke_env(script, binary, root) for script in scripts}
    unsupported = [name for name, env in environments.items() if env is None]
    if unsupported:
        print(
            "[release-gate] these smoke scripts cannot use an alternate binary; use the "
            f"default debug binary or run them separately: {', '.join(unsupported)}",
            file=sys.stderr,
        )
        return 2
    for script in scripts:
        step = run_command(
            script.name,
            [sys.executable, str(script)],
            binary,
            root,
            environments[script.name],
        )
        step["kind"] = "smoke"
        steps.append(step)
        if step["exit"] != 0 or step["binary_before"] != pinned_sha or step["binary_after"] != pinned_sha:
            if step["exit"] == 0:
                step["exit"] = 3
                step["error"] = "binary changed during step"
            break
    manifest = {
        "schema": 1,
        "gate": "scoria-gpui-release",
        "complete": not partial,
        "partial": partial,
        "pinned_binary": {"path": str(binary.relative_to(root)), "sha256": pinned_sha},
        "fixtures": fixture_hashes(root),
        "manual_suites": sorted(MANUAL_SMOKES),
        "commands": steps,
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
    }
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n")
    manifest_errors = verify_manifest(manifest, pinned_sha, root)
    if not partial:
        if not allow_incomplete:
            manifest_errors.extend(checklist_release_errors(rows))
    elif not allow_incomplete:
        manifest_errors.append("partial manifest requires --allow-incomplete")
    for error in manifest_errors:
        print(f"[release-gate] {error}", file=sys.stderr)
    if manifest_errors:
        return 1
    print(f"[release-gate] manifest written: {manifest_path}")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["check", "run", "verify"], nargs="?", default="check")
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--manifest", type=Path)
    parser.add_argument("--binary", type=Path, default=ROOT / "rust/app/target/debug/scoria")
    parser.add_argument("--output", type=Path, default=ROOT / "rust/visual/release-gate")
    parser.add_argument("--only")
    parser.add_argument("--skip-preflight", action="store_true")
    parser.add_argument("--allow-incomplete", action="store_true")
    parser.add_argument("--json", action="store_true")
    args = parser.parse_args(argv)
    root = args.root.resolve()
    rows = parse_checklist(root / "rust/parity-checklist.md")
    units = map_units(root / "rust/MAP.md")
    errors = validate_checklist(rows, units, root)
    if args.mode == "check":
        summary = summarize(rows)
        summary["errors"] = errors
        if args.json:
            print(json.dumps(summary, indent=2))
        else:
            for error in errors:
                print(f"error: {error}", file=sys.stderr)
            print(
                f"checklist: {summary['features_complete']}/{summary['features_total']} feature units closed, "
                f"{summary['support']} support rows, {summary['overall_complete']}"
            )
            for item in summary["incomplete"]:
                print(f"  phase {item['phase']}: {item['unit']} [{item['state']}] open={','.join(item['open_gates'])}")
        return 1 if errors else 0
    if errors:
        for error in errors:
            print(f"[release-gate] checklist error: {error}", file=sys.stderr)
        return 2
    if args.mode == "run":
        return run_gate(
            args.binary,
            args.output,
            args.only,
            args.skip_preflight,
            args.allow_incomplete,
            root,
            args.manifest,
        )
    manifest_path = args.manifest or (args.output / "release-manifest.json")
    if not manifest_path.exists():
        print(f"[release-gate] manifest not found: {manifest_path}", file=sys.stderr)
        return 2
    manifest = json.loads(manifest_path.read_text())
    pinned_hash = sha256(args.binary) if args.binary.exists() else None
    failure = []
    if not manifest.get("complete"):
        failure.append("manifest is partial or failed; run the full gate")
    failure.extend(verify_manifest(manifest, pinned_hash, root))
    if not args.allow_incomplete:
        failure.extend(checklist_release_errors(rows))
    summary = summarize(rows)
    for error in failure:
        print(f"[release-gate] {error}", file=sys.stderr)
    print(
        f"release gate: {'PASS' if not failure and summary['overall_complete'] else 'BLOCKED'} "
        f"({summary['features_complete']}/{summary['features_total']} feature units closed)"
    )
    return 0 if not failure and (summary["overall_complete"] or args.allow_incomplete) else 1


if __name__ == "__main__":
    raise SystemExit(main())
