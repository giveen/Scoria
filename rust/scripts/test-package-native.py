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
import os
import subprocess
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
    def test_reviewed_vendor_and_pdf_bytes_survive_windows_style_git_checkout(self):
        """Git's Windows text conversion must preserve archives and PDF xref bytes."""
        repository = package_native.ROOT
        names = subprocess.check_output(
            ["git", "ls-files", "-z", "--", "rust/vendor"], cwd=repository
        ).decode("utf-8").split("\0")
        names = [name for name in names if name]
        self.assertTrue(names)
        pdfs = sorted((repository / "rust/visual/native/plan-proof-pdf").glob("*.pdf"))
        self.assertTrue(pdfs)
        names.extend(path.relative_to(repository).as_posix() for path in pdfs)
        expected = {name: subprocess.check_output(["git", "show", ":" + name], cwd=repository) for name in names}
        for name in names:
            self.assertEqual((repository / name).read_bytes(), expected[name], name)
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, checkout = root / "source", root / "checkout"
            source.mkdir()
            checkout.mkdir()
            subprocess.run(["git", "init", "--quiet", str(source)], check=True)
            (source / ".gitattributes").write_bytes((repository / ".gitattributes").read_bytes())
            for name in names:
                target = source / name
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes((repository / name).read_bytes())
            subprocess.run(["git", "-c", "core.autocrlf=true", "add", "--", ".gitattributes", "rust"], cwd=source, check=True, capture_output=True)
            subprocess.run(["git", "-c", "core.autocrlf=true", "checkout-index", "--all", "--prefix=" + checkout.as_posix() + "/"], cwd=source, check=True, capture_output=True)
            for name in names:
                self.assertEqual((checkout / name).read_bytes(), expected[name], name)

    def reviewed_fixture(self, root):
        review = copy.deepcopy(next(review for review in package_native.distribution_reviews().values()
                                    if review.get("kind") != "reviewed-vendored"))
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

    def vendored_fixture(self, root):
        """Private synthetic published tree; the real review is tested separately."""
        root = root.resolve()
        source = root / "rust/vendor/gpui"
        source.mkdir(parents=True)
        original = {"Cargo.toml": b'fixture package metadata',
                    ".cargo_vcs_info.json": json.dumps({"git": {"sha1": "1" * 40}}).encode(),
                    "src/public.rs": b"original public source\n",
                    "LICENSE-APACHE": b"Verbatim supplied Apache notice\n",
                    "examples/image/color.svg.LICENSE": b"Verbatim supplied nested ISC notice\n"}
        for name, content in original.items():
            file = source / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(content)
        before = {name: hashlib.sha256(content).hexdigest() for name, content in original.items()}
        (source / "src/public.rs").write_bytes(b"reviewed patched public source\n")
        (source / "src/added.rs").write_bytes(b"reviewed new public API\n")
        notice_names = ["LICENSE-APACHE", "examples/image/color.svg.LICENSE"]
        notices = {name: before[name] for name in notice_names}
        patch_file = root / "rust/vendor/patches/public.patch"
        patch_file.parent.mkdir()
        patch_file.write_bytes(b"exact synthetic reviewed patch\n")
        provenance_file = root / "rust/vendor/gpui-provenance.json"
        provenance_file.write_text(json.dumps([{
            "name": "gpui", "version": "0.3.0",
            "source": "https://crates.io/api/v1/crates/gpui/0.3.0/download",
            "archive_sha256": "2" * 64, "registry": package_native.REGISTRY.removeprefix("registry+"),
            "notices_sha256": notices, "prototype_changed_files": ["src/public.rs", "src/added.rs"]
        }]), encoding="utf-8")
        review = {"kind": "reviewed-vendored", "name": "gpui", "version": "0.3.0", "source": None,
                  "path": "rust/vendor/gpui", "license": "Apache-2.0", "authors": [], "repository": "https://github.com/zed-industries/gpui", "license_file": None, "notices": notices,
                  "provenance": {"archive_url": "https://crates.io/api/v1/crates/gpui/0.3.0/download", "archive_sha256": "2" * 64,
                                 "published_tree_sha256": package_native.inventory_digest(before), "revision": "1" * 40,
                                 "manifest": "rust/vendor/gpui-provenance.json", "manifest_sha256": hashlib.sha256(provenance_file.read_bytes()).hexdigest(),
                                 "patch": "rust/vendor/patches/public.patch", "patch_sha256": hashlib.sha256(patch_file.read_bytes()).hexdigest(),
                                 "patched_files": {name: {"before": before.get(name), "after": hashlib.sha256((source / name).read_bytes()).hexdigest()} for name in ["src/public.rs", "src/added.rs"]}}}
        reviews = root / "reviews.json"
        reviews.write_text(json.dumps({"format": 1, "dependencies": [review]}), encoding="utf-8")
        dependency = {key: copy.deepcopy(review[key]) for key in ("name", "version", "source", "license", "authors", "repository", "license_file")}
        dependency.update(id="vendor", manifest_path=str(source / "Cargo.toml"))
        metadata = {"resolve": {"root": "app", "nodes": [{"id": "app", "deps": [{"pkg": "vendor"}]}, {"id": "vendor", "deps": []}]}, "packages": [{"id": "app"}, dependency]}
        (root / "rust/app").mkdir()
        (root / "rust/app/Cargo.toml").write_text('[package]\nversion="0.0.0-fixture"\n', encoding="utf-8")
        (root / "desktop").mkdir()
        for name in package_native.WEB_DESKTOP_FILES:
            (root / "desktop" / name).write_bytes((package_native.ROOT / "desktop" / name).read_bytes())
        for directory in package_native.WEB_DIRECTORIES:
            (root / directory).mkdir()
        (root / "src/i18n").mkdir()
        (root / "src/i18n/i18n.js").write_text("// fixture\n", encoding="utf-8")
        (root / "index.html").write_text("<html></html>\n", encoding="utf-8")
        (root / "quick-photo.html").write_text("<html></html>\n", encoding="utf-8")
        (root / "LICENSE").write_bytes((package_native.ROOT / "LICENSE").read_bytes())
        return source, review, metadata, reviews

    def test_checked_in_vendored_reviews_bind_public_tree_notices_and_maintained_patches(self):
        reviews = [review for review in package_native.distribution_reviews().values() if review.get("kind") == "reviewed-vendored"]
        self.assertEqual({(review["name"], review["version"]) for review in reviews}, {("gpui", "0.3.0"), ("gpui_platform_linux", "0.3.0"), ("regress", "0.12.0")})
        self.assertEqual(sum(len(review["provenance"]["patched_files"]) for review in reviews if review["name"] != "regress"), 4)
        for review in reviews:
            source = package_native.ROOT / review["path"]
            package = tomllib.loads((source / "Cargo.toml").read_text(encoding="utf-8"))["package"]
            dependency = {"name": package["name"], "version": package["version"], "source": None, "license": package["license"], "repository": package["repository"], "authors": package.get("authors", []), "license_file": package.get("license-file"), "manifest_path": str(source / "Cargo.toml")}
            approved = package_native.vendored_notices(dependency, source, review)
            self.assertEqual({name: hashlib.sha256(content).hexdigest() for name, content in approved.items()}, review["notices"])
            if review["name"] != "regress":
                self.assertEqual(review["notices"]["LICENSE-APACHE"], "752daf2fb234ca4a1fa372c073fe127f44b7b90fd2529ae44273a64f9d53da7a")
            if review["name"] == "gpui":
                self.assertEqual(review["notices"]["examples/image/color.svg.LICENSE"], "15baa9f3b16f68361ba3c9779e8051b079844d2013ee7a0a177662e86caa38b3")

    def test_reviewed_vendored_archive_copies_only_exact_root_and_nested_notices(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, review, metadata, reviews = self.vendored_fixture(root)
            with patch.object(package_native, "ROOT", root.resolve()), patch.object(package_native, "REVIEWS", reviews), patch.object(package_native, "command_text", side_effect=lambda args, **opts: "a" * 40 if "rev-parse" in args else ""):
                result = package_native.package(self.binary(root, "linux"), root / "out", "linux", "x86_64", metadata)
            with tarfile.open(result) as archive:
                files = {member.name.split("/", 1)[1]: archive.extractfile(member).read() for member in archive if member.isfile() and "/" in member.name}
            prefix = "third-party/gpui-0.3.0/"
            self.assertEqual({name.removeprefix(prefix) for name in files if name.startswith(prefix)}, set(review["notices"]))
            for name in review["notices"]:
                self.assertEqual(files[prefix + name], (source / name).read_bytes())
            record = json.loads(files["third-party/index.json"])[0]
            self.assertEqual(record["distribution_review"], {"manifest": "rust/distribution-reviews.json", **review})
            self.assertIsNone(record["source"])
            self.assertNotIn("source_included", record)
            self.assertFalse(any("crate-source.zip" in name or "public.rs" in name or str(root) in name for name in files))

    def test_vendored_gate_rejects_private_paths_changed_identity_and_metadata(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            _, _, metadata, reviews = self.vendored_fixture(root)
            changes = {"name": "other", "version": "0.3.1", "source": "path+file:///private", "manifest_path": str(root / "private/Cargo.toml"), "license": "MIT", "repository": "https://example.org/private", "authors": ["unreviewed"], "license_file": "../private"}
            with patch.object(package_native, "ROOT", root.resolve()), patch.object(package_native, "REVIEWS", reviews):
                for index, (field, value) in enumerate(changes.items()):
                    with self.subTest(field=field):
                        changed = copy.deepcopy(metadata)
                        changed["packages"][1][field] = value
                        with self.assertRaises(ValueError):
                            package_native.dependency_notices(changed, root / f"out-{index}")

    def test_vendored_rejects_mutated_private_missing_symlink_and_provenance_bytes(self):
        for case in ["private", "published", "patched", "missing", "notice", "no-notices", "nested-notice", "symlink-file", "symlink-crate", "revision", "review-revision", "archive-review", "manifest", "patch"]:
            with self.subTest(case=case), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                source, review, metadata, reviews = self.vendored_fixture(root)
                if case == "private":
                    (source / "private-token.txt").write_bytes(b"must never leave fixture")
                elif case == "published":
                    (source / "Cargo.toml").write_bytes(b"unreviewed published source mutation")
                elif case == "patched":
                    (source / "src/public.rs").write_bytes(b"unreviewed patch mutation")
                elif case == "missing":
                    (source / "Cargo.toml").unlink()
                elif case == "notice":
                    (source / "LICENSE-APACHE").write_bytes(b"different license text")
                elif case == "no-notices":
                    for name in review["notices"]:
                        (source / name).unlink()
                elif case == "nested-notice":
                    (source / "src/private.LICENSE").write_bytes(b"unreviewed notice")
                elif case.startswith("symlink"):
                    file = source / "Cargo.toml" if case == "symlink-file" else source
                    target = root / "outside"
                    if file.is_file():
                        target.write_bytes(file.read_bytes())
                        file.unlink()
                    else:
                        file.rename(target)
                    try:
                        file.symlink_to(target, target_is_directory=case == "symlink-crate")
                    except (OSError, NotImplementedError):
                        continue
                elif case == "revision":
                    (source / ".cargo_vcs_info.json").write_text(json.dumps({"git": {"sha1": "0" * 40}}), encoding="utf-8")
                elif case in ("review-revision", "archive-review"):
                    field = "revision" if case == "review-revision" else "archive_sha256"
                    review["provenance"][field] = "0" * (40 if field == "revision" else 64)
                    reviews.write_text(json.dumps({"format": 1, "dependencies": [review]}), encoding="utf-8")
                else:
                    (root / review["provenance"][case]).write_bytes(b"changed provenance")
                with patch.object(package_native, "ROOT", root.resolve()), patch.object(package_native, "REVIEWS", reviews):
                    output = root / "out"
                    with self.assertRaises(ValueError):
                        package_native.package(self.binary(root, "linux"), output, "linux", "x86_64", metadata)
                    self.assertFalse(list(output.glob("*.tar.gz")))
                    self.assertFalse(list(output.glob("*.sha256")))
                    self.assertFalse(list(root.rglob("crate-source.zip")))

    def test_vendored_manifest_rejects_unreviewed_kinds_paths_notices_and_provenance(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            _, review, _, reviews = self.vendored_fixture(root)
            changes = [{"kind": "path"}, {"path": "private"}, {"path": "rust/vendor/../private"}, {"source": "path+file:///private"}, {"notices": {"../LICENSE": "0" * 64}}, {"license_file": "../private"}]
            for field, value in {"archive_url": "file:///private.crate", "archive_sha256": "short", "published_tree_sha256": "short", "revision": "short", "manifest": "../private", "patch": "/private", "patched_files": {"../private": {"before": None, "after": "0" * 64}}}.items():
                changes.append({"provenance": {**review["provenance"], field: value}})
            for change in changes:
                with self.subTest(change=change):
                    reviews.write_text(json.dumps({"format": 1, "dependencies": [{**review, **change}]}), encoding="utf-8")
                    with patch.object(package_native, "REVIEWS", reviews), self.assertRaises(ValueError):
                        package_native.distribution_reviews()

    def test_git_archive_review_rejects_wrong_repository_revision_and_private_sources(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source, review, metadata, reviews = self.vendored_fixture(root)
            archive_url = review["repository"] + "/archive/" + review["provenance"]["revision"] + ".tar.gz"
            review["provenance"]["archive_url"] = archive_url
            manifest = root / review["provenance"]["manifest"]
            entries = json.loads(manifest.read_text())
            entries[0].update(source=archive_url, registry=None)
            manifest.write_text(json.dumps(entries))
            review["provenance"]["manifest_sha256"] = hashlib.sha256(manifest.read_bytes()).hexdigest()
            package_native.reviewed_vendored_schema(review)
            with patch.object(package_native, "ROOT", root):
                package_native.vendored_notices(metadata["packages"][1], source, review)
            for url in [archive_url.replace("1" * 40, "main"), archive_url.replace("1" * 40, "2" * 40), archive_url.replace("zed-industries", "private"), "file:///private/archive.tar.gz", archive_url + "?token=secret"]:
                candidate = copy.deepcopy(review)
                candidate["provenance"]["archive_url"] = url
                with self.subTest(url=url), self.assertRaises(ValueError):
                    package_native.reviewed_vendored_schema(candidate)

    def test_checked_in_review_matches_exact_locked_public_commit(self):
        reviews = package_native.distribution_reviews()
        git = [review for review in reviews.values() if review.get("kind") != "reviewed-vendored"]
        self.assertEqual(len(git), 1)
        review = git[0]
        locked = tomllib.loads((package_native.ROOT / "rust/app/Cargo.lock").read_text(encoding="utf-8"))
        locked = next(item for item in locked["package"] if item["name"] == "regress")
        for key in ("name", "version"):
            self.assertEqual(review[key], locked[key])
        self.assertNotIn("source", locked)
        vendored = next(item for item in reviews.values() if item.get("kind") == "reviewed-vendored" and item["name"] == "regress")
        self.assertEqual(vendored["provenance"]["revision"], review["revision"])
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
                        self.assertEqual(members["install.sh"].mode & 0o777, 0o755)
                        self.assertEqual(members["uninstall.sh"].mode & 0o777, 0o755)
                        self.assertIn(b"Exec=scoria-gpui\n", files["share/applications/com.scoria.gpui.desktop"])
                        self.assertIn(b"--prefix", files["install.sh"])
                        self.assertIn(b"com.scoria.gpui", files["uninstall.sh"])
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
                            self.assertEqual(stat.S_IMODE(members["install.command"].external_attr >> 16) & 0o777, 0o755)
                            self.assertEqual(stat.S_IMODE(members["uninstall.command"].external_attr >> 16) & 0o777, 0o755)
                            self.assertIn(b"--replace", files["install.command"])
                            self.assertIn(b"com.scoria.app", files["uninstall.command"])
                        else:
                            self.assertEqual(stat.S_IMODE(members["install.ps1"].external_attr >> 16) & 0o777, 0o755)
                            self.assertEqual(stat.S_IMODE(members["uninstall.ps1"].external_attr >> 16) & 0o777, 0o755)
                            self.assertIn(b"Remove-Item", files["uninstall.ps1"])
                            self.assertIn(b"Scoria-GPUI.exe", files["install.ps1"])
                manifest = json.loads(files["manifest.json"])
                self.assertEqual(files[manifest["binary"]], binary.read_bytes())
                self.assertEqual(manifest["binary_sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
                self.assertEqual(files["LICENSE"], (package_native.ROOT / "LICENSE").read_bytes())
                self.assertEqual(manifest["web_root"], "web")
                self.assertIs(manifest["signed"], False)
                expected_aids = {"linux": ["install.sh", "uninstall.sh"], "windows": ["install.ps1", "uninstall.ps1"], "macos": ["install.command", "uninstall.command"]}[system]
                self.assertEqual(manifest["install_aids"], expected_aids)
                release_path = result.with_name(result.name + ".release.json")
                release = package_native.verify_release_manifest(release_path)
                self.assertEqual(release["archive"], result.name)
                self.assertEqual(release["archive_sha256"], hashlib.sha256(result.read_bytes()).hexdigest())
                self.assertEqual(release["archive_size"], result.stat().st_size)
                self.assertEqual(release["binary_sha256"], hashlib.sha256(binary.read_bytes()).hexdigest())
                self.assertIs(release["signed"], False)
                self.assertIsNone(release["signature"])
                self.assertEqual(files["web/index.html"], (package_native.ROOT / "index.html").read_bytes())
                self.assertEqual(files["web/quick-photo.html"], (package_native.ROOT / "quick-photo.html").read_bytes())
                self.assertEqual(files["web/src/i18n/i18n.js"], (package_native.ROOT / "src/i18n/i18n.js").read_bytes())
                self.assertEqual(files["web/desktop/icon.png"], (package_native.ROOT / "desktop/icon.png").read_bytes())
                self.assertFalse(files["web/desktop/main.js"] if "web/desktop/main.js" in files else b"")
                self.assertFalse(any("node_modules" in name or "profile" in name for name in files))

    def test_linux_installer_is_safe_and_reversible_in_isolated_home(self):
        if os.name != "posix":
            self.skipTest("POSIX shell execution required")
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            result = package_native.package(self.binary(root, "linux"), root / "out", "linux", "x86_64")
            unpacked = root / "unpacked"
            unpacked.mkdir()
            with tarfile.open(result) as archive:
                archive.extractall(unpacked, filter="data")
            base = next(unpacked.iterdir())
            fake_home = root / "home"
            fake_home.mkdir()
            (fake_home / "keep.txt").write_text("unrelated", encoding="utf-8")
            env = dict(os.environ, HOME=str(fake_home), XDG_DATA_HOME=str(fake_home / ".local/share"), XDG_BIN_HOME=str(fake_home / ".local/bin"))
            prefix = fake_home / ".local/share/scoria-gpui"
            bin_dir = fake_home / ".local/bin"
            installed = subprocess.run([str(base / "install.sh"), "--prefix", str(prefix), "--bin-dir", str(bin_dir)], env=env, text=True, capture_output=True, check=True)
            self.assertIn("Installed Scoria GPUI", installed.stdout)
            self.assertEqual((prefix / "bin/scoria-gpui").read_bytes(), (base / "bin/scoria-gpui").read_bytes())
            self.assertTrue((prefix / "web/index.html").is_file())
            self.assertTrue((prefix / ".scoria-install").is_file())
            desktop = fake_home / ".local/share/applications/com.scoria.gpui.desktop"
            self.assertIn(f'Exec="{prefix}/bin/scoria-gpui"', desktop.read_text(encoding="utf-8"))
            self.assertTrue((fake_home / ".local/share/icons/hicolor/512x512/apps/com.scoria.gpui.png").is_file())
            link = bin_dir / "scoria-gpui"
            self.assertTrue(link.is_symlink())
            self.assertEqual(os.readlink(link), str(prefix / "bin/scoria-gpui"))
            # A second install is idempotent and refuses an unrelated launcher.
            subprocess.run([str(base / "install.sh"), "--prefix", str(prefix), "--bin-dir", str(bin_dir)], env=env, check=True, capture_output=True)
            (bin_dir / "scoria-gpui").unlink()
            (bin_dir / "scoria-gpui").write_text("other launcher", encoding="utf-8")
            refused = subprocess.run([str(base / "install.sh"), "--prefix", str(prefix), "--bin-dir", str(bin_dir)], env=env, capture_output=True)
            self.assertNotEqual(refused.returncode, 0)
            self.assertEqual((bin_dir / "scoria-gpui").read_text(encoding="utf-8"), "other launcher")
            (bin_dir / "scoria-gpui").unlink()
            (bin_dir / "scoria-gpui").symlink_to(prefix / "bin/scoria-gpui")
            # Unrelated prefixes are refused, while our recorded prefix uninstalls cleanly.
            unrelated = root / "unrelated"
            unrelated.mkdir()
            (unrelated / "keep.txt").write_text("keep", encoding="utf-8")
            refused = subprocess.run([str(base / "uninstall.sh"), "--prefix", str(unrelated), "--bin-dir", str(bin_dir)], env=env, capture_output=True)
            self.assertNotEqual(refused.returncode, 0)
            self.assertEqual((unrelated / "keep.txt").read_text(encoding="utf-8"), "keep")
            removed = subprocess.run([str(base / "uninstall.sh"), "--prefix", str(prefix), "--bin-dir", str(bin_dir)], env=env, text=True, capture_output=True, check=True)
            self.assertIn("Removed Scoria GPUI", removed.stdout)
            self.assertFalse(prefix.exists())
            self.assertFalse(link.exists() or link.is_symlink())
            self.assertFalse(desktop.exists())
            self.assertFalse((fake_home / ".local/share/icons/hicolor/512x512/apps/com.scoria.gpui.png").exists())
            self.assertTrue((fake_home / "keep.txt").is_file())
            self.assertTrue((unrelated / "keep.txt").is_file())
            for bad in ["/", str(fake_home)]:
                result_bad = subprocess.run([str(base / "install.sh"), "--prefix", bad, "--bin-dir", str(bin_dir)], env=env, capture_output=True)
                self.assertNotEqual(result_bad.returncode, 0)
            linked_prefix = root / "linked-prefix"
            linked_prefix.symlink_to(unrelated, target_is_directory=True)
            result_bad = subprocess.run([str(base / "install.sh"), "--prefix", str(linked_prefix), "--bin-dir", str(bin_dir)], env=env, capture_output=True)
            self.assertNotEqual(result_bad.returncode, 0)
            self.assertTrue((unrelated / "keep.txt").is_file())

    def test_release_manifest_detects_tampering_and_unsigned_claims(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            result = package_native.package(self.binary(root, "linux"), root / "out", "linux", "x86_64")
            release_path = result.with_name(result.name + ".release.json")
            original = json.loads(release_path.read_text(encoding="utf-8"))
            cli = subprocess.run([sys.executable, str(Path(__file__).with_name("package-native.py")), "--verify-release", str(release_path)], text=True, capture_output=True, check=True)
            self.assertTrue(json.loads(cli.stdout)["verified"])
            cases = {"digest": {"archive_sha256": "0" * 64}, "size": {"archive_size": original["archive_size"] + 1}, "platform": {"platform": "windows"}, "signed": {"signed": True}, "signature": {"signature": "ed25519:abc"}, "path": {"archive": "../escape.tar.gz"}}
            for name, change in cases.items():
                with self.subTest(case=name):
                    candidate = root / f"{name}.release.json"
                    candidate.write_text(json.dumps({**original, **change}), encoding="utf-8")
                    with self.assertRaises(ValueError):
                        package_native.verify_release_manifest(candidate)
            result.write_bytes(result.read_bytes() + b"tamper")
            with self.assertRaises(ValueError):
                package_native.verify_release_manifest(release_path)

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
