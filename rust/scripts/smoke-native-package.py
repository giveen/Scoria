#!/usr/bin/env python3
"""Launch the Linux review archive from an unrelated directory on a private desktop."""

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile

spec = importlib.util.spec_from_file_location("capture_native", Path(__file__).with_name("capture-native.py"))
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--output", type=Path, default=capture.ROOT / "rust/visual/native/package-smoke")
    args = parser.parse_args()
    archive = args.archive.resolve()
    output = args.output.resolve()
    original_cwd = Path.cwd()
    with tempfile.TemporaryDirectory(prefix="scoria-package-smoke-") as temporary:
        unpacked = Path(temporary)
        with tarfile.open(archive) as bundle:
            bundle.extractall(unpacked, filter="data")
        roots = list(unpacked.iterdir())
        if len(roots) != 1:
            raise RuntimeError("Expected a single archive root")
        base = roots[0]
        manifest = json.loads((base / "manifest.json").read_text())
        binary = base / manifest["binary"]
        with binary.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        if digest != manifest["binary_sha256"]:
            raise RuntimeError("Packaged binary checksum mismatch")
        unrelated = unpacked / "unrelated-working-directory"
        unrelated.mkdir()
        try:
            os.chdir(unrelated)
            help_result = subprocess.run([str(binary), "--help"], check=True, text=True,
                                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=10)
            if "Scoria GPUI" not in help_result.stdout:
                raise RuntimeError("Packaged executable did not print native help")
            with capture.NativeCapture(binary, output, software=True) as desktop:
                screens = []
                for screen in ("empty", "settings-general", "settings-providers", "settings-appearance"):
                    process, window, log, _ = desktop.open("basalt", screen)
                    try:
                        shot = desktop.shot(window, f"package-{screen}")
                        screens.append({"screen": screen, "screenshot": Path(shot).name})
                    finally:
                        desktop.close(process, window, log)
                report = {
                    "archive": archive.name, "binary_sha256": digest,
                    "package_manifest": manifest, "working_directory_outside_checkout": True,
                    "isolated_profiles": True, "software_rendering": True,
                    "checks": ["archive binary digest", "native help", *[f"native window: {s['screen']}" for s in screens]],
                    "screens": screens,
                    "limits": "Linux launch only; no real provider calls, install, signing, dependency bundling or platform runtime claim.",
                }
                (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
                comparison_spec = importlib.util.spec_from_file_location(
                    "compare", capture.ROOT / "rust/visual/compare.py"
                )
                comparison = importlib.util.module_from_spec(comparison_spec)
                comparison_spec.loader.exec_module(comparison)
                references = unpacked / "selected-references"
                references.mkdir()
                pairs = {}
                for screen in screens:
                    key = "basalt-" + screen["screen"]
                    original = capture.ROOT / "rust/visual/baseline" / f"electron-{key}.png"
                    (references / original.name).symlink_to(original)
                    pairs[key] = screen["screenshot"]
                comparison.compare(references, output, output / "comparison", pairs)
        finally:
            os.chdir(original_cwd)


if __name__ == "__main__":
    main()
