#!/usr/bin/env python3
"""Verify archive layouts and platform validation without requiring cross-platform execution."""

import hashlib
import copy
import importlib.util
import json
from pathlib import Path
import plistlib
import stat
import struct
import sys
import tarfile
import tempfile
import tomllib
import unittest
from unittest.mock import patch
import zipfile

spec = importlib.util.spec_from_file_location("package_native", Path(__file__).with_name("package-native.py"))
package_native = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package_native)


class Archives(unittest.TestCase):
    def reviewed_fixture(self, root):
        review = copy.deepcopy(next(iter(package_native.distribution_reviews().values())))
        source = root / "reviewed-checkout"
        source.mkdir()
        (source / "Cargo.toml").write_text("fixture metadata", encoding="utf-8")
        for name in review["notices"]:
            content = f"Verbatim fixture {name}: supplied copyright and conditions\n".encode()
            (source / name).write_bytes(content)
            review["notices"][name] = hashlib.sha256(content).hexdigest()
        dependency = {key: copy.deepcopy(review[key]) for key in
                      ("name", "version", "source", "license", "authors", "repository", "license_file")}
        dependency.update(id="reviewed", manifest_path=str(source / "Cargo.toml"))
        metadata = {"resolve": {"root": "app", "nodes": [
            {"id": "app", "deps": [{"pkg": "reviewed"}]}, {"id": "reviewed", "deps": []}
        ]}, "packages": [{"id": "app"}, dependency]}
        reviews = root / "reviews.json"
        reviews.write_text(json.dumps({"format": 1, "dependencies": [review]}), encoding="utf-8")
        return source, review, metadata, reviews

    def test_checked_in_review_matches_exact_locked_public_commit(self):
        reviews = package_native.distribution_reviews()
        self.assertEqual(len(reviews), 1)
        review = next(iter(reviews.values()))
        locked = tomllib.loads((package_native.ROOT / "rust/app/Cargo.lock").read_text(encoding="utf-8"))
        locked = next(item for item in locked["package"] if item["name"] == "regress")
        for key in ("name", "version", "source"):
            self.assertEqual(review[key], locked[key])
        self.assertEqual(review["revision"], "95c04041cd9b30249961eb80d950102c29c9586c")
        self.assertEqual(review["license"], "MIT OR Apache-2.0")
        self.assertEqual(review["repository"], "https://github.com/ridiculousfish/regress")
        self.assertEqual(review["notices"], {
            "LICENSE-MIT": "3f8a05fc8617c5ce569fa5a4f2301cd847fe00fa011bdaa8f353fd55a2691a54",
            "LICENSE-APACHE": "e36d55837170195cdf934aa6a48c0ad6efba1bde3f5b4a1b9259c171d5aeb647",
        })

    def test_reviewed_exact_git_notices_and_provenance_exclude_private_files(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, review, metadata, reviews = self.reviewed_fixture(root)
            (source / "private-token.txt").write_text("must never leave checkout", encoding="utf-8")
            (source / "src").mkdir()
            (source / "src/private.rs").write_text("private local source", encoding="utf-8")
            with patch.object(package_native, "REVIEWS", reviews):
                target = root / "notices"
                self.assertEqual(package_native.dependency_notices(metadata, target), 1)
                archive = package_native.package(self.binary(root, "linux"), root / "out",
                                                 "linux", "x86_64", metadata)
            packaged = target / "regress-0.12.0"
            self.assertEqual({file.name for file in packaged.iterdir()}, set(review["notices"]))
            for name, expected in review["notices"].items():
                self.assertEqual((packaged / name).read_bytes(), (source / name).read_bytes())
                self.assertEqual(hashlib.sha256((packaged / name).read_bytes()).hexdigest(), expected)
            record = json.loads((target / "index.json").read_text(encoding="utf-8"))[0]
            self.assertEqual(record["source"], review["source"])
            self.assertEqual(record["distribution_review"], {"manifest": "rust/distribution-reviews.json", **review})
            self.assertNotIn("source_included", record)
            with tarfile.open(archive) as bundle:
                files = {member.name.split("/", 1)[1]: bundle.extractfile(member).read()
                         for member in bundle if member.isfile() and "/" in member.name}
            prefix = "third-party/regress-0.12.0/"
            self.assertEqual({name.removeprefix(prefix) for name in files if name.startswith(prefix)},
                             set(review["notices"]))
            self.assertEqual(json.loads(files["third-party/index.json"])[0], record)

    def test_review_gate_rejects_other_revisions_sources_and_metadata(self):
        changes = {"name": "other", "version": "0.12.1", "source": None,
                   "license": "MIT", "repository": "https://example.org/private",
                   "authors": ["unreviewed local author"], "license_file": "../private"}
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            _, review, metadata, reviews = self.reviewed_fixture(root)
            sources = [None, "path+file:///private", "git+file:///private#" + review["revision"],
                       review["source"].replace(review["revision"], "0" * 40),
                       review["source"].replace("ridiculousfish", "unreviewed-owner")]
            with patch.object(package_native, "REVIEWS", reviews):
                for n, source in enumerate(sources):
                    with self.subTest(source=source):
                        changed = copy.deepcopy(metadata)
                        changed["packages"][1]["source"] = source
                        with self.assertRaisesRegex(ValueError, "Explicit distribution review"):
                            package_native.dependency_notices(changed, root / f"source-{n}")
                for n, (key, value) in enumerate(changes.items()):
                    with self.subTest(field=key):
                        changed = copy.deepcopy(metadata)
                        changed["packages"][1][key] = value
                        with self.assertRaises(ValueError):
                            package_native.dependency_notices(changed, root / f"field-{n}")

    def test_reviewed_git_rejects_changed_missing_extra_and_symlink_notices(self):
        for change in ("mutated", "missing", "extra", "directory", "symlink"):
            with self.subTest(change=change), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                source, _, metadata, reviews = self.reviewed_fixture(root)
                notice = source / "LICENSE-MIT"
                if change == "mutated":
                    notice.write_bytes(b"unreviewed replacement")
                elif change == "missing":
                    notice.unlink()
                elif change == "extra":
                    (source / "NOTICE-private").write_bytes(b"private unreviewed notice")
                elif change == "directory":
                    notice.unlink()
                    notice.mkdir()
                    (notice / "private").write_bytes(b"private directory content")
                else:
                    sentinel = root / "private"
                    sentinel.write_bytes(notice.read_bytes())
                    notice.unlink()
                    try:
                        notice.symlink_to(sentinel)
                    except (OSError, NotImplementedError):
                        continue  # Windows may not grant symlink creation; other rejection cases still run.
                with patch.object(package_native, "REVIEWS", reviews):
                    output = root / "out"
                    with self.assertRaises(ValueError):
                        package_native.package(self.binary(root, "linux"), output, "linux", "x86_64", metadata)
                    self.assertFalse(list(output.glob("*.tar.gz")))
                    self.assertFalse(list(output.glob("*.sha256")))

    def test_git_never_falls_back_to_distributing_checkout_source(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, _, metadata, reviews = self.reviewed_fixture(root)
            for name in ("LICENSE-MIT", "LICENSE-APACHE"):
                (source / name).unlink()
            (source / "private.txt").write_bytes(b"not a license")
            with patch.object(package_native, "REVIEWS", reviews), self.assertRaisesRegex(ValueError, "missing"):
                package_native.dependency_notices(metadata, root / "notices")
            self.assertFalse(list(root.rglob("crate-source.zip")))

    def test_review_manifest_rejects_unsafe_names_and_nonexact_provenance(self):
        changes = [
            {"notices": {"../private": "0" * 64}},
            {"notices": {"/private": "0" * 64}},
            {"notices": {"LICENSE/private": "0" * 64}},
            {"notices": {}},
            {"revision": "95c0404"},
            {"source": "git+file:///private#" + "0" * 40},
            {"license_file": "../private"},
            {"unreviewed_extra_field": True},
        ]
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            _, review, _, reviews = self.reviewed_fixture(root)
            for changed in changes:
                with self.subTest(changed=changed):
                    data = {"format": 1, "dependencies": [{**review, **changed}]}
                    reviews.write_text(json.dumps(data), encoding="utf-8")
                    with patch.object(package_native, "REVIEWS", reviews), self.assertRaises(ValueError):
                        package_native.distribution_reviews()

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
