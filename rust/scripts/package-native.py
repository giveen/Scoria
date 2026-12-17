#!/usr/bin/env python3
"""Create review archives from an already-built native binary; never build Electron."""

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import platform
import plistlib
import re
import shutil
import stat
import struct
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[2]
REVIEWS = ROOT / "rust/distribution-reviews.json"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
NOTICE_PREFIXES = ("license", "licence", "copying", "notice", "unlicense")


def review_relative(name):
    return (isinstance(name, str) and name and "\\" not in name
            and not PurePosixPath(name).is_absolute()
            and all(re.fullmatch(r"[A-Za-z0-9_.+-]+", part) and part not in (".", "..")
                    for part in name.split("/")))


def sha256_text(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value)


def reviewed_vendored_schema(review):
    fields = {"kind", "name", "version", "source", "path", "license", "repository", "license_file", "authors", "notices", "provenance"}
    if set(review) != fields or review["source"] is not None:
        raise ValueError("Invalid reviewed-vendored fields")
    if (not all(isinstance(review[key], str) and review[key] for key in ("name", "version", "license", "repository"))
            or not re.fullmatch(r"[A-Za-z0-9_+-]+", review["name"])
            or review["path"] != f'rust/vendor/{review["name"]}'
            or not isinstance(review["authors"], list) or not all(isinstance(author, str) for author in review["authors"])):
        raise ValueError("Invalid reviewed-vendored identity")
    repository = urlsplit(review["repository"])
    if repository.scheme != "https" or not repository.hostname or repository.username or repository.password or repository.query or repository.fragment:
        raise ValueError("Reviewed-vendored repository must be public HTTPS")
    notices = review["notices"]
    if not isinstance(notices, dict) or not notices or any(
        not review_relative(name) or not (PurePosixPath(name).name.lower().startswith(NOTICE_PREFIXES)
                                          or PurePosixPath(name).name.lower().endswith(".license"))
        or not sha256_text(digest) for name, digest in notices.items()
    ):
        raise ValueError("Invalid reviewed-vendored notices")
    if review["license_file"] is not None and (not isinstance(review["license_file"], str) or review["license_file"] not in notices):
        raise ValueError("Reviewed-vendored license file must be an explicit notice")
    provenance = review["provenance"]
    expected = {"archive_url", "archive_sha256", "published_tree_sha256", "revision", "manifest", "manifest_sha256", "patch", "patch_sha256", "patched_files"}
    if not isinstance(provenance, dict) or set(provenance) != expected:
        raise ValueError("Invalid reviewed-vendored provenance")
    registry_archive = f'https://crates.io/api/v1/crates/{review["name"]}/{review["version"]}/download'
    # GitHub archives are admitted only at an exact public repository revision;
    # the complete original tree and every maintained change remain hash-bound.
    git_archive = (f'{review["repository"]}/archive/{provenance["revision"]}.tar.gz'
                   if repository.hostname == "github.com" and repository.port is None
                   and re.fullmatch(r"/[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+", repository.path)
                   else None)
    if (provenance["archive_url"] != registry_archive and (git_archive is None or provenance["archive_url"] != git_archive)
            or not isinstance(provenance["revision"], str) or not re.fullmatch(r"[0-9a-f]{40}", provenance["revision"])
            or any(not sha256_text(provenance[key]) for key in ("archive_sha256", "published_tree_sha256", "manifest_sha256", "patch_sha256"))
            or any(not review_relative(provenance[key]) or not provenance[key].startswith("rust/vendor/") for key in ("manifest", "patch"))):
        raise ValueError("Reviewed-vendored provenance must identify exact public bytes")
    files = provenance["patched_files"]
    if not isinstance(files, dict) or not files or any(
        not review_relative(name) or not isinstance(change, dict) or set(change) != {"before", "after"}
        or change["before"] is not None and not sha256_text(change["before"])
        or not sha256_text(change["after"]) for name, change in files.items()
    ):
        raise ValueError("Invalid reviewed-vendored patched file hashes")


def regular_bytes(file, maximum=32 * 1024 * 1024):
    if file.is_symlink() or not file.is_file():
        raise ValueError("Reviewed source must contain regular files")
    flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    with os.fdopen(os.open(file, flags), "rb") as stream:
        if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
            raise ValueError("Reviewed source must contain regular files")
        content = stream.read(maximum + 1)
    if len(content) > maximum:
        raise ValueError("Reviewed source file exceeds the bounded review size")
    return content


def inventory_digest(files):
    return hashlib.sha256(json.dumps(files, sort_keys=True, separators=(",", ":"), ensure_ascii=True).encode("ascii")).hexdigest()


def owned_review_path(relative):
    path = ROOT / relative
    current = ROOT
    for component in PurePosixPath(relative).parts:
        current = current / component
        if current.is_symlink():
            raise ValueError("Symlink in reviewed vendored path")
    if path.resolve(strict=True) != path or not path.is_relative_to(ROOT / "rust/vendor"):
        raise ValueError("Reviewed vendored path is outside the canonical repository vendor root")
    return path


def vendored_notices(dependency, source, review):
    label = dependency["name"] + "-" + dependency["version"]
    expected = owned_review_path(review["path"])
    if Path(dependency["manifest_path"]) != expected / "Cargo.toml" or source != expected:
        raise ValueError(f"Reviewed vendored dependency path changed: {label}")
    for field in ("license", "repository", "license_file", "authors"):
        if dependency.get(field) != review[field]:
            raise ValueError(f"Reviewed vendored metadata changed ({field}): {label}")
    provenance = review["provenance"]
    for key in ("manifest", "patch"):
        content = regular_bytes(owned_review_path(provenance[key]))
        if hashlib.sha256(content).hexdigest() != provenance[key + "_sha256"]:
            raise ValueError(f"Reviewed vendored {key} provenance changed: {label}")
        if key == "manifest":
            entries = json.loads(content)
            if not isinstance(entries, list) or not all(isinstance(item, dict) for item in entries):
                raise ValueError(f"Invalid reviewed vendored archive provenance: {label}")
            entry = next((item for item in entries if item.get("name") == review["name"] and item.get("version") == review["version"]), None)
            if (entry is None or entry.get("source") != provenance["archive_url"]
                    or entry.get("archive_sha256") != provenance["archive_sha256"]
                    or entry.get("registry") != (None if provenance["archive_url"].startswith("https://github.com/") else REGISTRY.removeprefix("registry+"))
                    or entry.get("notices_sha256") != review["notices"]
                    or set(entry.get("prototype_changed_files", [])) != set(provenance["patched_files"])):
                raise ValueError(f"Reviewed vendored archive provenance changed: {label}")
    files, observed = {}, set()
    for file in sorted(source.rglob("*")):
        if file.is_symlink():
            raise ValueError(f"Symlink in reviewed vendored source: {label}")
        if file.is_dir():
            continue
        name = file.relative_to(source).as_posix()
        if not review_relative(name):
            raise ValueError(f"Invalid reviewed vendored source path: {label}")
        files[name] = hashlib.sha256(regular_bytes(file)).hexdigest()
        if file.name.lower().startswith(NOTICE_PREFIXES) or file.name.lower().endswith(".license"):
            observed.add(name)
    if observed != set(review["notices"]):
        raise ValueError(f"Unreviewed or missing vendored notices: {label}")
    original = files.copy()
    for name, change in provenance["patched_files"].items():
        if files.get(name) != change["after"]:
            raise ValueError(f"Reviewed vendored patched source changed: {label}")
        if change["before"] is None:
            original.pop(name)
        else:
            original[name] = change["before"]
    if inventory_digest(original) != provenance["published_tree_sha256"]:
        raise ValueError(f"Reviewed vendored published source changed: {label}")
    vcs = json.loads(regular_bytes(source / ".cargo_vcs_info.json"))
    if vcs.get("git", {}).get("sha1") != provenance["revision"]:
        raise ValueError(f"Reviewed vendored revision changed: {label}")
    approved = {}
    for name, digest in review["notices"].items():
        content = regular_bytes(source / name, 1024 * 1024)
        if hashlib.sha256(content).hexdigest() != digest:
            raise ValueError(f"Reviewed vendored notice content changed: {label}")
        approved[name] = content
    return approved


def command_text(arguments, **options):
    # Cargo's JSON is UTF-8 on Windows too; the process locale may still be cp1252.
    return subprocess.check_output(arguments, encoding="utf-8", **options)


def distribution_reviews():
    """Only exact reviewed Git commits or inventoried public vendors pass this gate."""
    data = json.loads(REVIEWS.read_text(encoding="utf-8"))
    if (not isinstance(data, dict) or type(data.get("format")) is not int
            or data["format"] != 1 or not isinstance(data.get("dependencies"), list)):
        raise ValueError("Invalid distribution review manifest")
    reviews = {}
    for review in data["dependencies"]:
        if isinstance(review, dict) and review.get("kind") == "reviewed-vendored":
            reviewed_vendored_schema(review)
            key = (review["name"], review["version"], None)
            if key in reviews:
                raise ValueError("Duplicate reviewed-vendored dependency identity")
            reviews[key] = review
            continue
        fields = {"name", "version", "source", "revision", "license", "repository", "license_file", "authors", "notices"}
        if not isinstance(review, dict) or set(review) != fields:
            raise ValueError("Invalid distribution review fields")
        revision = review.get("revision", "")
        repository = review.get("repository", "")
        if (not all(isinstance(review[field], str) and review[field]
                    for field in ("name", "version", "source", "revision", "license", "repository"))
                or not isinstance(review["authors"], list)
                or not all(isinstance(author, str) for author in review["authors"])):
            raise ValueError("Invalid distribution review metadata")
        url = urlsplit(repository)
        if (not re.fullmatch(r"[0-9a-f]{40}", revision) or url.scheme != "https"
                or not url.hostname or url.username or url.password or url.query or url.fragment
                or review.get("source") != f"git+{repository}?rev={revision}#{revision}"):
            raise ValueError("Distribution review must identify an exact public HTTPS Git revision")
        notices = review.get("notices")
        if not isinstance(notices, dict) or not notices:
            raise ValueError("Distribution review requires explicit notice hashes")
        if review["license_file"] is not None and (not isinstance(review["license_file"], str)
                                                     or review["license_file"] not in notices):
            raise ValueError("Declared reviewed license file must be an approved notice")
        for name, digest in notices.items():
            if (not re.fullmatch(r"[A-Za-z0-9_.+-]+", name) or name in (".", "..")
                    or not name.lower().startswith(NOTICE_PREFIXES)
                    or not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest)):
                raise ValueError("Invalid reviewed dependency notice")
        key = tuple(review.get(field) for field in ("name", "version", "source"))
        if not all(isinstance(value, str) and value for value in key) or key in reviews:
            raise ValueError("Duplicate or invalid dependency review identity")
        reviews[key] = review
    return reviews


def reviewed_notices(dependency, source, review):
    """Return only approved bytes; never archive an entire Git/path checkout."""
    label = dependency["name"] + "-" + dependency["version"]
    for field in ("license", "repository", "license_file", "authors"):
        if dependency.get(field) != review.get(field):
            raise ValueError(f"Reviewed dependency metadata changed ({field}): {label}")
    observed = {entry.name for entry in source.iterdir()
                if entry.name.lower().startswith(NOTICE_PREFIXES)}
    if observed != set(review["notices"]):
        raise ValueError(f"Unreviewed or missing dependency notices: {label}")
    approved = {}
    for name, expected in review["notices"].items():
        file = source / name
        if file.is_symlink() or not file.is_file():
            raise ValueError(f"Reviewed dependency notice is not a regular file: {label}/{name}")
        # Read exactly once so checked bytes, rather than a raced second read, are copied.
        flags = os.O_RDONLY | getattr(os, "O_BINARY", 0) | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
        with os.fdopen(os.open(file, flags), "rb") as stream:
            if not stat.S_ISREG(os.fstat(stream.fileno()).st_mode):
                raise ValueError(f"Reviewed dependency notice is not a regular file: {label}/{name}")
            content = stream.read(1024 * 1024 + 1)
        if len(content) > 1024 * 1024:
            raise ValueError(f"Reviewed dependency notice is too large: {label}/{name}")
        if hashlib.sha256(content).hexdigest() != expected:
            raise ValueError(f"Reviewed dependency notice content changed: {label}/{name}")
        approved[name] = content
    return approved


def dependency_notices(metadata, destination):
    """Keep dependency-supplied notices; preserve source when a crate omits its license files."""
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    pending = [metadata["resolve"]["root"]]
    selected = set()
    while pending:
        current = pending.pop()
        if current not in selected:
            selected.add(current)
            pending.extend(dep["pkg"] for dep in nodes[current]["deps"])
    records = []
    reviews = distribution_reviews()
    destination.mkdir()
    for dependency in metadata["packages"]:
        if dependency["id"] not in selected or dependency["id"] == metadata["resolve"]["root"]:
            continue
        label = dependency["name"] + "-" + dependency["version"]
        if not re.fullmatch(r"[A-Za-z0-9_.+-]+", label):
            raise ValueError("Invalid dependency archive name")
        # A packaging invocation must never accidentally distribute a private path/git checkout.
        reviewed = None
        if dependency["source"] != REGISTRY:
            reviewed = reviews.get((dependency["name"], dependency["version"], dependency["source"]))
            if reviewed is None:
                raise ValueError(f"Explicit distribution review required for dependency {label}")
        source = Path(dependency["manifest_path"]).parent.resolve()
        target = destination / label
        record = {key: dependency.get(key) for key in ("name", "version", "source", "license", "authors", "repository")}
        if reviewed is not None:
            approved = (vendored_notices(dependency, source, reviewed)
                        if reviewed.get("kind") == "reviewed-vendored" else reviewed_notices(dependency, source, reviewed))
            target.mkdir()
            for name, content in approved.items():
                (target / name).parent.mkdir(parents=True, exist_ok=True)
                (target / name).write_bytes(content)
            record["distribution_review"] = {"manifest": "rust/distribution-reviews.json", **reviewed}
            records.append(record)
            continue
        notices = [entry for entry in source.iterdir() if entry.name.lower().startswith(
            NOTICE_PREFIXES
        )]
        if dependency.get("license_file"):
            declared = (source / dependency["license_file"]).resolve(strict=True)
            if not declared.is_relative_to(source):
                raise ValueError(f"License outside dependency {label}")
            notices.append(declared)
        target.mkdir()
        if notices:
            for notice in set(notices):
                if notice.is_symlink():
                    raise ValueError(f"Symlink in dependency notices: {label}")
                if notice.is_dir():
                    for child in notice.rglob("*"):
                        if child.is_symlink():
                            raise ValueError(f"Symlink in dependency notices: {label}")
                    shutil.copytree(notice, target / notice.name, dirs_exist_ok=True)
                else:
                    shutil.copyfile(notice, target / notice.name)
        else:
            # Cargo packages sometimes supply only SPDX metadata and source-level notices.
            # Keep their exact distributed source rather than inventing copyright attribution.
            with zipfile.ZipFile(target / "crate-source.zip", "w", compression=zipfile.ZIP_DEFLATED) as archive:
                for member in sorted(source.rglob("*")):
                    if member.is_symlink():
                        raise ValueError(f"Symlink in dependency source: {label}")
                    if member.is_file():
                        archive.write(member, member.relative_to(source).as_posix())
            record["source_included"] = True
        records.append(record)
    (destination / "index.json").write_text(json.dumps(records, indent=2) + "\n", encoding="utf-8")
    return len(records)


def binary_target(binary):
    """Reject mislabeled binaries before generating platform-specific launch metadata."""
    with binary.open("rb") as stream:
        header = stream.read(64)
        if header[:4] == b"\x7fELF":
            if header[4:6] != b"\x02\x01":
                raise ValueError("Only 64-bit little-endian ELF binaries are supported")
            return "linux", {62: "x86_64", 183: "aarch64"}[struct.unpack_from("<H", header, 18)[0]]
        if header[:2] == b"MZ":
            stream.seek(struct.unpack_from("<I", header, 60)[0])
            pe = stream.read(6)
            if pe[:4] != b"PE\0\0":
                raise ValueError("Invalid PE signature")
            return "windows", {0x8664: "x86_64", 0xAA64: "aarch64"}[struct.unpack_from("<H", pe, 4)[0]]
        if header[:4] == b"\xcf\xfa\xed\xfe":
            return "macos", {0x01000007: "x86_64", 0x0100000C: "aarch64"}[struct.unpack_from("<I", header, 4)[0]]
    raise ValueError("Unsupported native executable format")


def package(binary, output, system, arch, metadata=None):
    binary = binary.resolve(strict=True)
    if not binary.is_file():
        raise ValueError("Binary must be a regular file")
    try:
        actual = binary_target(binary)
    except (KeyError, struct.error) as error:
        raise ValueError("Unsupported or truncated native binary") from error
    if actual != (system, arch):
        raise ValueError(f"Binary target {actual} does not match {(system, arch)}")
    version = tomllib.loads((ROOT / "rust/app/Cargo.toml").read_text())["package"]["version"]
    name = f"Scoria-GPUI-{version}-{system}-{arch}"
    output.mkdir(parents=True, exist_ok=True)
    extension = ".tar.gz" if system == "linux" else ".zip"
    destination = output / (name + extension)
    with tempfile.TemporaryDirectory(prefix=".scoria-package-", dir=output) as temporary:
        staging = Path(temporary)
        base = staging / name
        base.mkdir()
        if system == "macos":
            app = base / "Scoria GPUI.app/Contents"
            executable = app / "MacOS/scoria"
            executable.parent.mkdir(parents=True)
            (app / "Resources").mkdir()
            # PNG-backed icns: the existing 512px application icon is embedded unchanged.
            icon = (ROOT / "desktop/icon.png").read_bytes()
            if icon[:8] != b"\x89PNG\r\n\x1a\n" or struct.unpack_from(">II", icon, 16) != (512, 512):
                raise ValueError("Application icon must be a 512px square PNG")
            icon_chunk = b"ic09" + struct.pack(">I", len(icon) + 8) + icon
            (app / "Resources/Scoria.icns").write_bytes(
                b"icns" + struct.pack(">I", len(icon_chunk) + 8) + icon_chunk
            )
            (app / "Info.plist").write_bytes(plistlib.dumps({
                "CFBundleExecutable": "scoria",
                "CFBundleIdentifier": "com.scoria.app",
                "CFBundleName": "Scoria GPUI",
                "CFBundleDisplayName": "Scoria GPUI",
                "CFBundlePackageType": "APPL",
                "CFBundleShortVersionString": version,
                "CFBundleVersion": version,
                "CFBundleIconFile": "Scoria.icns",
                "NSHighResolutionCapable": True,
            }))
        elif system == "windows":
            executable = base / "Scoria-GPUI.exe"
        else:
            executable = base / "bin/scoria-gpui"
            executable.parent.mkdir()
            desktop = base / "share/applications/com.scoria.gpui.desktop"
            desktop.parent.mkdir(parents=True)
            desktop.write_text(
                "[Desktop Entry]\nType=Application\nName=Scoria GPUI\n"
                "Comment=Native Scoria migration preview\nExec=scoria-gpui\n"
                "Icon=com.scoria.gpui\nTerminal=false\nCategories=Utility;\n"
                "StartupWMClass=scoria\n", encoding="utf-8"
            )
            icon = base / "share/icons/hicolor/512x512/apps/com.scoria.gpui.png"
            icon.parent.mkdir(parents=True)
            shutil.copyfile(ROOT / "desktop/icon.png", icon)
        shutil.copyfile(binary, executable)
        executable.chmod(0o755)
        shutil.copyfile(ROOT / "LICENSE", base / "LICENSE")
        dependency_count = dependency_notices(metadata, base / "third-party") if metadata else 0
        (base / "README.txt").write_text(
            "Scoria GPUI migration preview\n\n"
            "This native port is incomplete. Electron remains the reference application.\n"
            "Run with --profile PATH to use an isolated review profile. The default native\n"
            "profile is scoria-gpui in the platform local-data directory; Electron data and\n"
            "credentials are not automatically migrated. Do not share a live profile.\n\n"
            "Linux: run bin/scoria-gpui. A desktop entry and icon are under share/;\n"
            "the desktop entry requires bin/ on PATH. System dependencies include\n"
            "fontconfig, FreeType, X11/XCB, xkbcommon/X11, Wayland and Vulkan (a working\n"
            "hardware or software driver). This archive does not bundle those libraries.\n"
            "Windows: run Scoria-GPUI.exe. macOS: open Scoria GPUI.app.\n"
            "Windows and macOS archives are unsigned development builds; signing,\n"
            "notarization, installers and updates remain separate migration work.\n\n"
            "Optional features require installed Chrome/Chromium, ffmpeg, poppler tools,\n"
            "unzip, provider CLIs or MCP servers. No Electron/Node runtime is needed for\n"
            "the native UI. No models, accounts, profiles or credentials are bundled.\n",
            encoding="utf-8",
        )
        revision = command_text(
            ["git", "rev-parse", "HEAD"], cwd=ROOT
        ).strip()
        with executable.open("rb") as stream:
            binary_digest = hashlib.file_digest(stream, "sha256").hexdigest()
        dirty = bool(command_text(
            ["git", "status", "--porcelain", "--untracked-files=no"], cwd=ROOT
        ).strip())
        manifest = {
            "version": version, "platform": system, "architecture": arch,
            "source_revision_at_packaging": revision, "source_dirty_at_packaging": dirty,
            "binary": executable.relative_to(base).as_posix(),
            "binary_sha256": binary_digest,
            "dependency_notice_entries": dependency_count,
        }
        (base / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
        archive = staging / destination.name
        if system == "linux":
            with tarfile.open(archive, "w:gz") as bundle:
                bundle.add(base, arcname=name)
        else:
            with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as bundle:
                for member in sorted(base.rglob("*")):
                    if member.is_file():
                        bundle.write(member, member.relative_to(staging).as_posix())
        with archive.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        os.replace(archive, destination)
        checksum = staging / "checksum"
        checksum.write_text(f"{digest}  {destination.name}\n", encoding="ascii")
        os.replace(checksum, destination.with_name(destination.name + ".sha256"))
    return destination


def main():
    systems = {"Linux": "linux", "Darwin": "macos", "Windows": "windows"}
    architectures = {"AMD64": "x86_64", "arm64": "aarch64"}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--output", type=Path, default=ROOT / "rust/dist")
    parser.add_argument("--platform", choices=["linux", "macos", "windows"],
                        default=systems.get(platform.system()))
    parser.add_argument("--arch", choices=["x86_64", "aarch64"],
                        default=architectures.get(platform.machine(), platform.machine()))
    parser.add_argument("--target", help="Cargo target triple; defaults to the installed Rust host")
    args = parser.parse_args()
    try:
        host = command_text(["rustc", "+1.100.1", "-vV"])
        target = args.target or next(line.removeprefix("host: ") for line in host.splitlines() if line.startswith("host: "))
        target_platform = "windows" if "windows" in target else "macos" if "apple-darwin" in target else "linux" if "linux" in target else None
        if target_platform != args.platform or target.split("-")[0] != args.arch:
            raise ValueError("Cargo --target must match the binary platform and architecture")
        metadata = json.loads(command_text([
            "cargo", "+1.100.1", "metadata", "--locked", "--offline", "--filter-platform", target,
            "--format-version", "1", "--manifest-path", str(ROOT / "rust/app/Cargo.toml"),
        ], cwd=ROOT))
        print(package(args.binary, args.output, args.platform, args.arch, metadata))
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Cannot package native application: {error}\n")


if __name__ == "__main__":
    main()
