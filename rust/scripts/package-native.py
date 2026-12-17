#!/usr/bin/env python3
"""Create review archives from an already-built native binary; never build Electron."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import struct
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[2]


def command_text(arguments, **options):
    # Cargo's JSON is UTF-8 on Windows too; the process locale may still be cp1252.
    return subprocess.check_output(arguments, encoding="utf-8", **options)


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
    destination.mkdir()
    for dependency in metadata["packages"]:
        if dependency["id"] not in selected or dependency["id"] == metadata["resolve"]["root"]:
            continue
        label = dependency["name"] + "-" + dependency["version"]
        if not re.fullmatch(r"[A-Za-z0-9_.+-]+", label):
            raise ValueError("Invalid dependency archive name")
        # A packaging invocation must never accidentally distribute a private path/git checkout.
        if dependency["source"] != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError(f"Explicit distribution review required for dependency {label}")
        source = Path(dependency["manifest_path"]).parent.resolve()
        notices = [entry for entry in source.iterdir() if entry.name.lower().startswith(
            ("license", "licence", "copying", "notice", "unlicense")
        )]
        if dependency.get("license_file"):
            declared = (source / dependency["license_file"]).resolve(strict=True)
            if not declared.is_relative_to(source):
                raise ValueError(f"License outside dependency {label}")
            notices.append(declared)
        target = destination / label
        target.mkdir()
        record = {key: dependency.get(key) for key in ("name", "version", "license", "authors", "repository")}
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
