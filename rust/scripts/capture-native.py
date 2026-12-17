#!/usr/bin/env python3
"""Capture the real GPUI X11 window with an isolated profile and display."""

import argparse
import hashlib
import json
import os
import re
import select
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
TABS = ["general", "composer", "notifications", "memory", "rules", "providers", "mcp", "usage", "appearance", "about"]
DEFAULT_SCREENS = ["empty", "conversation", *[f"settings-{tab}" for tab in TABS]]


def run(arguments, env, timeout=10, check=True):
    return subprocess.run(arguments, env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout, check=check)


class NativeCapture:
    def __init__(self, binary, output, software=False):
        self.binary = binary.resolve()
        self.output = output.resolve()
        self.output.mkdir(parents=True, exist_ok=True)
        self.session = tempfile.TemporaryDirectory(prefix="scoria-native-visual-")
        self.temporary = Path(self.session.name)
        self.env = os.environ.copy()
        self.env["XDG_CACHE_HOME"] = str(self.temporary / "cache")
        self.env["SCORIA_SKILLS_HOME"] = str(self.temporary / "skills-home")
        self.env["SCORIA_CHATS_HOME"] = str(self.temporary / "chats")
        # A malformed CLI-provider fixture must never discover or spawn the
        # user's installed CLI, including absolute fallback install locations.
        self.env["SCORIA_OWNED_CLI_ROOT"] = str(self.temporary)
        # Native power/system integrations must never affect the host during captures.
        self.env["DBUS_SYSTEM_BUS_ADDRESS"] = f"unix:path={self.temporary / 'no-system-bus'}"
        self.env["DBUS_SESSION_BUS_ADDRESS"] = f"unix:path={self.temporary / 'no-session-bus'}"
        self.env["SDL_AUDIODRIVER"] = "dummy"
        self.env["PULSE_SERVER"] = f"unix:{self.temporary / 'no-pulse-server'}"
        self.env.pop("WAYLAND_DISPLAY", None)
        self.env["XDG_SESSION_TYPE"] = "x11"
        if software:
            self.env["LIBGL_ALWAYS_SOFTWARE"] = "1"
            driver = Path("/usr/share/vulkan/icd.d/lvp_icd.json")
            if driver.is_file():
                self.env["VK_ICD_FILENAMES"] = str(driver)
        self.xserver = None
        self.xlog = None
        self.display_read_fd = None
        self.expected_size = (1280, 840)

    def __enter__(self):
        for command in ["Xvfb", "xdotool", "import"]:
            if not shutil.which(command):
                raise RuntimeError(f"Required capture command missing: {command}")
        if not self.binary.is_file():
            raise RuntimeError(f"Native binary not built: {self.binary}")
        self.source_binary = self.binary
        pinned_binary = self.temporary / "scoria"
        shutil.copy2(self.binary, pinned_binary)
        self.binary = pinned_binary
        with self.binary.open("rb") as binary_file:
            self.binary_sha256 = hashlib.file_digest(binary_file, "sha256").hexdigest()
        self.xlog = (self.output / "xvfb.log").open("w")
        # Xvfb atomically reserves its own display; parallel smoke runs cannot pick the same one.
        read_fd, write_fd = os.pipe()
        try:
            self.xserver = subprocess.Popen(["Xvfb", "-displayfd", str(write_fd), "-noreset", "-screen", "0", getattr(self, "display_size", "1600x1000x24"), "-nolisten", "tcp", "-ac"], pass_fds=(write_fd,), stdout=self.xlog, stderr=subprocess.STDOUT)
            os.close(write_fd)
            write_fd = None
            if not select.select([read_fd], [], [], 5)[0]:
                raise RuntimeError("Xvfb did not become ready")
            display = os.read(read_fd, 128).decode("ascii").strip()
            if not display.isdigit() or self.xserver.poll() is not None:
                raise RuntimeError("Xvfb exited; see xvfb.log")
            self.env["DISPLAY"] = f":{display}"
            # Xorg may report readiness again while initializing its first client.
            # Keep the pipe reader alive until the server exits, avoiding EPIPE.
            self.display_read_fd = read_fd
            read_fd = None
            return self
        except BaseException:
            if self.xserver and self.xserver.poll() is None:
                self.xserver.terminate()
                self.xserver.wait(timeout=5)
            self.xlog.close()
            self.session.cleanup()
            raise
        finally:
            if read_fd is not None:
                os.close(read_fd)
            if write_fd is not None:
                os.close(write_fd)

    def __exit__(self, *_):
        if self.xserver:
            self.xserver.terminate()
            try:
                self.xserver.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.xserver.kill()
                self.xserver.wait()
        if self.xlog:
            self.xlog.close()
        if self.display_read_fd is not None:
            os.close(self.display_read_fd)
            self.display_read_fd = None
        self.session.cleanup()

    def open(self, theme, screen, profile=None):
        profile = profile or Path(tempfile.mkdtemp(prefix="profile-", dir=self.temporary))
        command = [str(self.binary), "--profile", str(profile)]
        if theme is not None:
            command.extend(["--theme", theme])
        base_screen = screen.removesuffix("-bottom")
        if base_screen == "usage-accounts":
            command.extend(["--fixture", "--screen", "settings-usage"])
        elif base_screen.startswith(("settings-", "provider-")):
            command.extend(["--screen", base_screen])
        elif base_screen in ["calendar", "split", "effort", "skills", "routine", "economy"]:
            command.extend(["--fixture", "--screen", base_screen])
        elif base_screen in ["conversation", "notes", "model-picker", "chat-menu", "search"]:
            command.append("--fixture")
        elif base_screen not in ["empty", "temporary"]:
            raise RuntimeError(f"No implemented native capture route for {screen}")
        logfile = self.output / f"native-{theme}-{screen}.log"
        log = logfile.open("w")
        process = subprocess.Popen(command, env=self.env, stdout=log, stderr=subprocess.STDOUT)
        try:
            for _ in range(200):
                if process.poll() is not None:
                    raise RuntimeError(f"Native app exited {process.returncode}; see {logfile.name}")
                found = run(["xdotool", "search", "--onlyvisible", "--pid", str(process.pid), "--name", "^Scoria GPUI$"], self.env, check=False)
                if found.returncode == 0 and found.stdout.strip():
                    window = found.stdout.strip().splitlines()[-1]
                    forced_size = getattr(self, "window_size", (1280, 840))
                    if forced_size is not None:
                        run(["xdotool", "windowsize", window, str(forced_size[0]), str(forced_size[1])], self.env)
                    run(["xdotool", "windowmove", window, "0", "0"], self.env)
                    run(["xdotool", "windowfocus", "--sync", window], self.env)
                    time.sleep(0.8)
                    return process, window, log, profile
                time.sleep(0.05)
            raise RuntimeError(f"Native window not created; see {logfile.name}")
        except BaseException:
            self.close(process, None, log)
            raise

    def close(self, process, window, log):
        # A closing window can consume Ctrl+Q before its synthetic key releases arrive.
        # Terminate only the isolated child and release input before the next window opens.
        run(["xdotool", "keyup", "ctrl", "alt", "shift", "Super_L", "q"], self.env, check=False)
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(timeout=3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        log.close()

    def shot(self, window, name):
        # Evidence is checked out by native Windows CI too. UI labels such as
        # "Shortcut:" must not create filenames that Windows cannot represent.
        name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', '-', name).rstrip(' .')
        target = self.output / f"gpui-{name}.png"
        run(["import", "-window", window, "PNG:" + str(target)], self.env, timeout=15)
        with Image.open(target) as image:
            if image.size != self.expected_size:
                raise RuntimeError(f"Unexpected screenshot size {image.size} for {name}")
            if all(low == high for low, high in image.convert("RGB").getextrema()):
                raise RuntimeError(f"Native window is blank for {name}")
        return target.name

    def capture(self, theme, screen):
        process, window, log, profile = self.open(theme, screen)
        try:
            if screen.endswith("-bottom"):
                run(["xdotool", "mousemove", "--window", window, "950", "650", "click", "--repeat", "30", "--delay", "15", "5"], self.env)
            elif screen in ["notes", "model-picker", "search", "temporary", "chat-menu"]:
                point = {"notes": (328, 32), "model-picker": (943, 786), "search": (26, 29), "temporary": (213, 29), "chat-menu": (1204,32)}[screen]
                run(["xdotool", "mousemove", "--window", window, str(point[0]), str(point[1]), "click", "1"], self.env)
            elif screen == "routine":
                run(["xdotool", "mousemove", "--window", window, "1180", "56", "click", "1"], self.env)
            time.sleep(0.4)
            return {"theme": theme, "screen": screen, "file": self.shot(window, f"{theme}-{screen}"), "status": "captured"}
        finally:
            self.close(process, window, log)

    def electron_fonts(self):
        # Reuse the original disposable Electron harness, stopping after a CDP font probe.
        source = (ROOT / "rust/scripts/capture-electron.cjs").read_text()
        source = source.replace("const root = path.resolve(__dirname, '../..');", "const root = " + json.dumps(str(ROOT)) + ";")
        probe = """
 await js(`settings.open(); void 0`);
 await settle();
 win.webContents.debugger.attach('1.3');
 await win.webContents.debugger.sendCommand('DOM.enable');
 await win.webContents.debugger.sendCommand('CSS.enable');
 const documentNode = await win.webContents.debugger.sendCommand('DOM.getDocument');
 report.fonts = {};
 for (const selector of ['body','.settings-page-title','.settings-label','.settings-hint','.composer-placeholder']) {
  const node = await win.webContents.debugger.sendCommand('DOM.querySelector',{nodeId:documentNode.root.nodeId,selector});
  const platform = await win.webContents.debugger.sendCommand('CSS.getPlatformFontsForNode',{nodeId:node.nodeId});
  const computed = await js(`(()=>{const e=document.querySelector(${JSON.stringify(selector)}),s=getComputedStyle(e);return {family:s.fontFamily,size:s.fontSize,weight:s.fontWeight,lineHeight:s.lineHeight,letterSpacing:s.letterSpacing}})()`);
  report.fonts[selector] = {computed,platform};
 }
 finish(); return;
"""
        source = source.replace(" report.settingsTabs = await js(", probe + "\n report.settingsTabs = await js(", 1)
        probe_file = self.temporary / "font-probe.cjs"
        probe_file.write_text(source)
        environment = dict(self.env, SCORIA_VISUAL_OUTPUT=str(self.output / "electron-font-probe"))
        result = run([str(ROOT / "node_modules/.bin/electron"), str(probe_file), "--no-sandbox", "--force-device-scale-factor=1"], environment, timeout=40)
        return json.loads((self.output / "electron-font-probe/report.json").read_text())["fonts"]

    def interactions(self, instruction_point, composer_point):
        process, window, log, profile = self.open("basalt", "settings-general")
        checks = []
        preferences = profile / "store/native-preferences.json"

        def click(point):
            run(["xdotool", "mousemove", "--window", window, str(point[0]), str(point[1]), "click", "1"], self.env)
            time.sleep(0.15)

        def keys(*names):
            run(["xdotool", "key", "--clearmodifiers", *names], self.env)
            time.sleep(0.2)

        def verify(name, expected):
            value = None
            for _ in range(40):
                if preferences.exists():
                    value = json.loads(preferences.read_text()).get("instructions")
                    if value == expected:
                        break
                time.sleep(0.05)
            checks.append({"name": name, "passed": value == expected, "expected": expected, "actual": value})

        try:
            click(instruction_point)
            text = "Native physical keyboard check"
            run(["xdotool", "type", "--clearmodifiers", "--delay", "8", text], self.env)
            verify("Native text input saves settings", text)
            self.shot(window, "basalt-settings-general-input-check")
            keys("ctrl+a", "ctrl+c", "ctrl+x")
            verify("Select all and cut update persisted setting", "")
            keys("ctrl+v")
            verify("Native clipboard paste restores setting", text)
            keys("ctrl+z")
            verify("Native undo restores prior setting", "")
            keys("ctrl+y")
            verify("Native redo restores setting", text)
            # Switch settings pages with an actual mouse and return to General.
            click((335, 215))
            self.shot(window, "basalt-settings-composer-click-check")
            click((335, 177))
            verify("Settings survive page navigation", text)
            keys("Escape")
            time.sleep(0.25)
            click(composer_point)
            run(["xdotool", "type", "--clearmodifiers", "--delay", "8", "Native Enter smoke test"], self.env)
            time.sleep(0.4)
            self.shot(window, "basalt-composer-input-check")
            keys("Return")
            time.sleep(0.4)
            self.shot(window, "basalt-enter-check")
            checks.append({"name": "Physical Enter sent to composer", "status": "screenshot captured for visual verification", "file": "gpui-basalt-enter-check.png"})
        finally:
            self.close(process, window, log)
        # Restart against the same disposable profile: prove persistence across process lifetime.
        process, window, log, _ = self.open("basalt", "settings-general", profile)
        try:
            verify("Settings persist after native app restart", text)
            self.shot(window, "basalt-settings-general-restart-check")
        finally:
            self.close(process, window, log)
        return checks


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "rust/app/target/debug/scoria")
    parser.add_argument("--output", type=Path, default=ROOT / "rust/visual/native")
    parser.add_argument("--themes", default="basalt,dark,light")
    parser.add_argument("--screens", default=",".join(DEFAULT_SCREENS))
    parser.add_argument("--software", action="store_true", help="Use Mesa lavapipe for the disposable X display")
    parser.add_argument("--fonts-only", action="store_true", help="Probe original Electron platform fonts via CDP")
    parser.add_argument("--interactions", action="store_true", help="Exercise actual native keyboard, clipboard, page clicks and persistence")
    parser.add_argument("--instruction-point", default="650,580")
    parser.add_argument("--composer-point", default="650,500")
    parser.add_argument("--baseline-matrix",action="store_true",help="Capture the exact Electron reference matrix and report unsupported screens")
    args = parser.parse_args()
    report = {"source": "real GPUI native X11 window", "viewport": {"width": 1280, "height": 840}, "captures": [], "missing": []}
    with NativeCapture(args.binary, args.output, args.software) as capture:
        if args.fonts_only:
            fonts = capture.electron_fonts()
            (args.output / "electron-fonts.json").write_text(json.dumps(fonts, indent=2) + "\n")
            print(json.dumps(fonts, indent=2))
            return 0
        report["binary"] = str(capture.source_binary)
        report["binary_sha256"] = capture.binary_sha256
        matrix=[(theme,screen) for theme in args.themes.split(',') for screen in filter(None,args.screens.split(','))]
        if args.baseline_matrix:
            original=json.loads((ROOT/'rust/visual/baseline/report.json').read_text())
            matrix=[tuple(Path(name).stem.removeprefix('electron-').split('-',1)) for name in original['screenshots']]
        for theme,screen in matrix:
                try:
                    result = capture.capture(theme, screen)
                    report["captures"].append(result)
                    print(json.dumps(result), flush=True)
                except (RuntimeError, subprocess.SubprocessError) as error:
                    result = {"theme": theme, "screen": screen, "error": str(error)}
                    report["missing"].append(result)
                    print(json.dumps(result), flush=True)
                (args.output / "capture-report.json").write_text(json.dumps(report, indent=2) + "\n")
        if args.interactions:
            point = lambda value: tuple(int(part) for part in value.split(","))
            report["interactions"] = capture.interactions(point(args.instruction_point), point(args.composer_point))
            (args.output / "capture-report.json").write_text(json.dumps(report, indent=2) + "\n")
    return 1 if report["missing"] or any(check.get("passed") is False for check in report.get("interactions", [])) else 0


if __name__ == "__main__":
    raise SystemExit(main())
