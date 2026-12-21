#!/usr/bin/env python3
"""Launch the Linux review archive from an unrelated directory on a private desktop."""

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import socket
import subprocess
import tarfile
import tempfile
import time
import urllib.request

spec = importlib.util.spec_from_file_location("capture_native", Path(__file__).with_name("capture-native.py"))
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)
package_spec = importlib.util.spec_from_file_location("package_native", Path(__file__).with_name("package-native.py"))
package_native = importlib.util.module_from_spec(package_spec)
package_spec.loader.exec_module(package_native)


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
        for aid in manifest.get("install_aids", []):
            script = base / aid
            if not script.is_file() or not (script.stat().st_mode & 0o111):
                raise RuntimeError(f"Packaged installer aid is missing or not executable: {aid}")
        release_path = archive.with_name(archive.name + ".release.json")
        if release_path.is_file():
            release = package_native.verify_release_manifest(release_path)
            if release["binary_sha256"] != digest or release["archive_sha256"] != hashlib.sha256(archive.read_bytes()).hexdigest():
                raise RuntimeError("Packaged release manifest does not match the archive")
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
                # The packaged binary runs from the extracted archive (not the pinned
                # copy) so its LAN web server resolves the bundled web/ directory.
                with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as probe:
                    probe.bind(("0.0.0.0", 0))
                    web_port = probe.getsockname()[1]
                web_profile = desktop.temporary / "packaged-web-profile"
                web_profile.mkdir()
                (web_profile / "web-access.json").write_text(
                    json.dumps({"enabled": True, "port": web_port}), encoding="utf-8"
                )
                web_env = dict(desktop.env)
                web_env.pop("SCORIA_WEB_PORT", None)
                web_env.pop("SCORIA_WEB_ROOT", None)
                web_log = (output / "packaged-web.log").open("w")
                web_process = subprocess.Popen(
                    [str(binary), "--profile", str(web_profile), "--screen", "settings-general"],
                    env=web_env, cwd=unrelated, stdout=web_log, stderr=subprocess.STDOUT,
                )
                web_page = ""
                try:
                    deadline = time.monotonic() + 20
                    while time.monotonic() < deadline:
                        try:
                            with urllib.request.urlopen(
                                f"http://127.0.0.1:{web_port}/", timeout=2
                            ) as response:
                                web_page = response.read().decode("utf-8", "replace")
                                break
                        except OSError:
                            time.sleep(0.1)
                finally:
                    web_process.terminate()
                    try:
                        web_process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        web_process.kill()
                        web_process.wait()
                    web_log.close()
                if "/__web/shim.js" not in web_page or '<script src="src/' not in web_page:
                    raise RuntimeError("Packaged binary did not serve its bundled web app")
                report = {
                    "archive": archive.name, "binary_sha256": digest,
                    "package_manifest": manifest, "working_directory_outside_checkout": True,
                    "isolated_profiles": True, "software_rendering": True,
                    "checks": ["archive binary digest", "installer aids present and executable", "release manifest verified when present", "native help", *[f"native window: {s['screen']}" for s in screens], "packaged LAN web server serves bundled web/ app page"],
                    "screens": screens,
                    "web_access": {"port": web_port, "page_has_shim_and_app_scripts": True, "served_from": "web/"},
                    "limits": "Linux launch only; installer/uninstaller scripts are verified separately by unit tests, and this smoke does not execute them, make real provider calls, sign the app, bundle system dependencies or claim Windows/macOS runtime parity.",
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
