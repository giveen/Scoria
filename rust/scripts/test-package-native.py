#!/usr/bin/env python3
"""Verify archive layouts and platform validation without requiring cross-platform execution."""

import hashlib
import importlib.util
import json
from pathlib import Path
import plistlib
import stat
import struct
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch
import zipfile

spec = importlib.util.spec_from_file_location("package_native", Path(__file__).with_name("package-native.py"))
package_native = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package_native)


class Archives(unittest.TestCase):
    def test_utf8_subprocess_metadata_under_legacy_windows_locale(self):
        with tempfile.TemporaryDirectory() as temporary:
            script = Path(temporary) / "metadata.py"
            script.write_text(
                "import sys\nsys.stdout.buffer.write(" + repr('{"author":"😁"}'.encode("utf-8")) + ")\n",
                encoding="ascii",
            )
            with patch("locale.getencoding", return_value="cp1252"):
                metadata = json.loads(package_native.command_text([sys.executable, str(script)]))
            self.assertEqual(metadata["author"], "😁")

    def binary(self, root, system):
        header = bytearray(128)
        if system == "linux":
            header[:6] = b"\x7fELF\x02\x01"
            struct.pack_into("<H", header, 18, 62)
        elif system == "windows":
            header[:2] = b"MZ"
            struct.pack_into("<I", header, 60, 64)
            header[64:68] = b"PE\0\0"
            struct.pack_into("<H", header, 68, 0x8664)
        else:
            header[:4] = b"\xcf\xfa\xed\xfe"
            struct.pack_into("<I", header, 4, 0x01000007)
        binary = root / "test-binary"
        binary.write_bytes(header)
        return binary

    def test_layouts_checksums_and_native_launch_metadata(self):
        for system in ("linux", "windows", "macos"):
            with self.subTest(system=system), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                binary = self.binary(root, system)
                result = package_native.package(binary, root / "out", system, "x86_64")
                checksum = result.with_name(result.name + ".sha256").read_text()
                self.assertEqual(checksum, f"{hashlib.sha256(result.read_bytes()).hexdigest()}  {result.name}\n")
                if system == "linux":
                    with tarfile.open(result) as archive:
                        members = {item.name.split("/", 1)[1]: item for item in archive if "/" in item.name and item.isfile()}
                        files = {name: archive.extractfile(member).read() for name, member in members.items()}
                        self.assertEqual(members["bin/scoria-gpui"].mode & 0o777, 0o755)
                        self.assertIn(b"Exec=scoria-gpui\n", files["share/applications/com.scoria.gpui.desktop"])
                else:
                    with zipfile.ZipFile(result) as archive:
                        members = {item.filename.split("/", 1)[1]: item for item in archive.infolist()}
                        files = {name: archive.read(member) for name, member in members.items()}
                        if system == "macos":
                            app = "Scoria GPUI.app/Contents/"
                            info = plistlib.loads(files[app + "Info.plist"])
                            self.assertEqual(info["CFBundleExecutable"], "scoria")
                            self.assertEqual(info["CFBundleIdentifier"], "com.scoria.app")
                            self.assertEqual(files[app + "Resources/Scoria.icns"][:12], b"icns" + struct.pack(">I", len(files[app + "Resources/Scoria.icns"])) + b"ic09")
                            self.assertTrue(stat.S_IMODE(members[app + "MacOS/scoria"].external_attr >> 16) & 0o111)
                manifest = json.loads(files["manifest.json"])
                self.assertEqual(files[manifest["binary"]], binary.read_bytes())
                self.assertEqual(manifest["binary_sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
                self.assertEqual(files["LICENSE"], (package_native.ROOT / "LICENSE").read_bytes())
                self.assertFalse(any("node_modules" in name or "profile" in name for name in files))

    def test_wrong_platform_does_not_publish_archive(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            with self.assertRaisesRegex(ValueError, "does not match"):
                package_native.package(self.binary(root, "linux"), root / "out", "windows", "x86_64")
            self.assertFalse((root / "out").exists())

    def test_invalid_binary_does_not_publish_archive(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            binary = root / "wrong"
            binary.write_text("not an executable")
            with self.assertRaises(ValueError):
                package_native.package(binary, root / "out", "linux", "x86_64")
            self.assertFalse((root / "out").exists())

    def test_reachable_dependency_notices_and_missing_license_source(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / "crate"
            source.mkdir()
            (source / "Cargo.toml").write_text("crate metadata")
            (source / "lib.rs").write_text("// original source-level notice\n")
            metadata = {
                "resolve": {"root": "app", "nodes": [
                    {"id": "app", "deps": [{"pkg": "dep"}]}, {"id": "dep", "deps": []}
                ]},
                "packages": [
                    {"id": "app"},
                    {"id": "dep", "name": "sample", "version": "1.0",
                     "source": "registry+https://github.com/rust-lang/crates.io-index",
                     "manifest_path": str(source / "Cargo.toml"), "license": "MIT",
                     "authors": ["Original author"], "repository": "https://example.org/sample"},
                    {"id": "unreachable", "name": "must-not-be-distributed"},
                ],
            }
            target = root / "source-notices"
            self.assertEqual(package_native.dependency_notices(metadata, target), 1)
            with zipfile.ZipFile(target / "sample-1.0/crate-source.zip") as archive:
                self.assertEqual(archive.read("lib.rs"), (source / "lib.rs").read_bytes())
            self.assertTrue(json.loads((target / "index.json").read_text())[0]["source_included"])
            (source / "LICENSE").write_text("Verbatim supplied copyright and license")
            target = root / "license-notices"
            package_native.dependency_notices(metadata, target)
            self.assertEqual((target / "sample-1.0/LICENSE").read_bytes(), (source / "LICENSE").read_bytes())
            self.assertFalse((target / "sample-1.0/crate-source.zip").exists())
            metadata["packages"][1]["source"] = None
            with self.assertRaisesRegex(ValueError, "Explicit distribution review"):
                package_native.dependency_notices(metadata, root / "private-notices")


if __name__ == "__main__":
    unittest.main()
