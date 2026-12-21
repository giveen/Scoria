#!/usr/bin/env python3
"""Real native app -> physical Web access switch -> LAN HTTP/WebSocket bridge -> restart."""
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import importlib.util
import json
import os
import socket
import struct
import threading
import time
from pathlib import Path

from PIL import Image, ImageOps

ROOT = Path(__file__).resolve().parents[2]


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(filename))
    result = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(result)
    return result


capture = module("web_capture", "capture-native.py")
controls = module("web_controls", "smoke-native-controls.py")


def read(path, default=None):
    try:
        return json.loads(Path(path).read_text())
    except (FileNotFoundError, json.JSONDecodeError):
        return default


def wait(condition, label, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if condition():
                return
        except (ConnectionError, OSError, KeyError, ValueError):
            pass
        time.sleep(0.05)
    raise AssertionError(label)


def free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        sock.bind(("0.0.0.0", 0))
        return sock.getsockname()[1]


class _FeedHandler(BaseHTTPRequestHandler):
    def do_GET(self):
        body = self.server.feed_body
        self.send_response(200)
        self.send_header("Content-Type", "text/calendar")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *args):
        pass


def start_feed_server(ics):
    server = ThreadingHTTPServer(("127.0.0.1", 0), _FeedHandler)
    server.feed_body = ics.encode()
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_address[1]}/feed.ics", server


def http(address, method, path):
    host, port = address.split(":")
    with socket.create_connection((host, int(port)), timeout=5) as sock:
        sock.sendall(
            f"{method} {path} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n".encode()
        )
        data = b""
        while True:
            chunk = sock.recv(65536)
            if not chunk:
                break
            data += chunk
    head, _, body = data.partition(b"\r\n\r\n")
    lines = head.decode("latin1").split("\r\n")
    status = int(lines[0].split()[1])
    headers = {}
    for line in lines[1:]:
        if ":" in line:
            name, value = line.split(":", 1)
            headers[name.strip().lower()] = value.strip()
    return status, headers, body


def ws_connect(host, port, origin=None, key="dGhlIHNhbXBsZSBub25jZQ=="):
    sock = socket.create_connection((host, port), timeout=5)
    lines = [
        "GET /__web/ws HTTP/1.1",
        f"Host: {host}:{port}",
        "Connection: Upgrade",
        "Upgrade: websocket",
        "Sec-WebSocket-Version: 13",
    ]
    if key:
        lines.append(f"Sec-WebSocket-Key: {key}")
    if origin:
        lines.append(f"Origin: {origin}")
    sock.sendall(("\r\n".join(lines) + "\r\n\r\n").encode())
    head = b""
    while b"\r\n\r\n" not in head:
        chunk = sock.recv(4096)
        if not chunk:
            break
        head += chunk
    status = head.split(b"\r\n", 1)[0]
    if b" 101 " not in status:
        sock.close()
        return None, status.decode("latin1")
    return WebSocket(sock), status.decode("latin1")


class WebSocket:
    def __init__(self, sock):
        self.sock = sock
        self.sock.settimeout(5)
        self.buffer = b""

    def send(self, text):
        payload = text.encode()
        mask = os.urandom(4)
        header = bytearray([0x81])
        if len(payload) < 126:
            header.append(0x80 | len(payload))
        elif len(payload) < 65536:
            header.append(0x80 | 126)
            header.extend(struct.pack(">H", len(payload)))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack(">Q", len(payload)))
        header.extend(mask)
        masked = bytes(byte ^ mask[index % 4] for index, byte in enumerate(payload))
        self.sock.sendall(bytes(header) + masked)

    def receive(self):
        def exact(count):
            data = b""
            while len(data) < count:
                chunk = self.sock.recv(count - len(data))
                if not chunk:
                    raise ConnectionError("websocket closed")
                data += chunk
            return data

        while True:
            first, second = exact(2)
            opcode = first & 0x0F
            length = second & 0x7F
            if length == 126:
                length = struct.unpack(">H", exact(2))[0]
            elif length == 127:
                length = struct.unpack(">Q", exact(8))[0]
            if second & 0x80:
                mask = exact(4)
                payload = exact(length)
                payload = bytes(byte ^ mask[index % 4] for index, byte in enumerate(payload))
            else:
                payload = exact(length)
            if opcode == 1:
                return payload.decode()
            if opcode == 9:
                # Answer ping with a masked pong so heartbeat keeps the socket open.
                mask = os.urandom(4)
                self.sock.sendall(
                    bytes([0x8A, 0x80 | len(payload)])
                    + mask
                    + bytes(byte ^ mask[index % 4] for index, byte in enumerate(payload))
                )
            elif opcode == 8:
                raise ConnectionError("websocket closed")

    def ask(self, channel, args, request_id=1):
        self.send(json.dumps({"t": "invoke", "id": request_id, "channel": channel, "args": args}))
        while True:
            message = json.loads(self.receive())
            if message.get("t") == "result" and message.get("id") == request_id:
                return message

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass


class Flow:
    def __init__(self, ui, window):
        self.ui = ui
        self.window = window

    def shot(self, name):
        return self.ui.shot(self.window, name)

    def click(self, x, y):
        capture.run(
            ["xdotool", "mousemove", "--window", self.window, str(x), str(y), "click", "1"],
            self.ui.env,
        )
        time.sleep(0.25)


def main():
    output = ROOT / "rust/visual/native/web-smoke"
    output.mkdir(parents=True, exist_ok=True)
    report = {"checks": [], "error": None}
    port = free_port()
    try:
        with capture.NativeCapture(ROOT / "rust/app/target/debug/scoria", output, software=True) as ui:
            report["binary_sha256"] = ui.binary_sha256
            ui.env["SCORIA_WEB_PORT"] = str(port)
            ui.env["SCORIA_WEB_ROOT"] = str(ROOT)
            profile = ui.temporary / "profile"
            profile.mkdir()
            flow = None
            process = window = log = None
            ws = None
            try:
                process, window, log, profile = ui.open("basalt", "settings-general", profile)
                flow = Flow(ui, window)

                def check(name, passed):
                    report["checks"].append({"name": name, "passed": bool(passed)})
                    if not passed:
                        raise AssertionError(name)

                try:
                    http("127.0.0.1:" + str(port), "GET", "/")
                    report["checks"].append(
                        {"name": "Web access is off before the switch is turned on", "passed": False}
                    )
                    raise AssertionError("Web server started without being enabled")
                except OSError:
                    pass
                report["checks"].append(
                    {"name": "Web access is off before the switch is turned on", "passed": True}
                )
                report["checks"].append(
                    {
                        "name": "App starts with Web access off and no web-access.json",
                        "passed": not (profile / "web-access.json").exists(),
                    }
                )

                capture.run(
                    [
                        "xdotool",
                        "mousemove",
                        "--window",
                        window,
                        "950",
                        "650",
                        "click",
                        "--repeat",
                        "20",
                        "--delay",
                        "20",
                        "5",
                    ],
                    ui.env,
                )
                time.sleep(0.4)
                _, y = controls.word_point(flow, "Web", min_x=400)
                flow.click(977, y)
                address = "127.0.0.1:" + str(port)

                def serving():
                    return http(address, "GET", "/")[0] == 200

                wait(serving, "Physical Web access switch did not start the server")
                saved = read(profile / "web-access.json", {})
                report["checks"].append(
                    {
                        "name": "Physical switch starts the LAN server on SCORIA_WEB_PORT",
                        "passed": saved == {"enabled": True, "port": port},
                    }
                )
                report["checks"].append(
                    {
                        "name": "web-access.json persists the enabled choice and port",
                        "passed": saved == {"enabled": True, "port": port},
                    }
                )

                status, headers, body = http(address, "GET", "/")
                text = body.decode("utf-8", "replace")
                shim_at = text.find("/__web/shim.js")
                script_at = text.find('<script src="src/')
                report["checks"].append(
                    {
                        "name": "Served page is the app page with the shim before app scripts",
                        "passed": status == 200
                        and headers.get("content-type") == "text/html; charset=utf-8"
                        and 0 <= shim_at < script_at,
                    }
                )
                status, headers, body = http(address, "GET", "/__web/shim.js")
                shim = body.decode("utf-8", "replace")
                report["checks"].append(
                    {
                        "name": "Shim carries the Source channel tables and keys snapshot",
                        "passed": status == 200
                        and "window.openghost" in shim
                        and '"llm.models":"llm:models"' in shim
                        and '"store.read":"store:read"' in shim
                        and "put('webUpload'" in shim,
                    }
                )
                report["checks"].append(
                    {
                        "name": "App scripts are served while main-process code and traversal are refused",
                        "passed": http(address, "GET", "/src/i18n/i18n.js")[0] == 200
                        and http(address, "GET", "/desktop/main.js")[0] == 404
                        and http(address, "GET", "/src/../desktop/main.js")[0] == 404
                        and http(address, "GET", "/%2e%2e/package.json")[0] == 404
                        and http(address, "POST", "/")[0] == 405,
                    }
                )
                rejected, line = ws_connect("127.0.0.1", port, origin="http://evil.test")
                report["checks"].append(
                    {
                        "name": "Cross-origin WebSocket upgrade is rejected",
                        "passed": rejected is None and " 403 " in line,
                    }
                )
                ws, line = ws_connect("127.0.0.1", port, origin=f"http://{address}")
                report["checks"].append(
                    {
                        "name": "Same-origin WebSocket upgrade succeeds",
                        "passed": ws is not None and " 101 " in line,
                    }
                )
                if ws is None:
                    raise AssertionError("No WebSocket connection")
                written = ws.ask(
                    "store:write",
                    ["chats/web-smoke", {"id": "web-smoke", "messages": [{"role": "user"}]}],
                    1,
                )
                read_back = ws.ask("store:read", ["chats/web-smoke"], 2)
                stored = read(profile / "store/chats/web-smoke.json")
                report["checks"].append(
                    {
                        "name": "Browser invoke reaches the native store and reads the same file",
                        "passed": written.get("ok") is True
                        and read_back.get("ok") is True
                        and read_back.get("value", {}).get("id") == "web-smoke"
                        and stored is not None
                        and stored.get("id") == "web-smoke",
                    }
                )
                removed = ws.ask("store:remove", ["chats/web-smoke"], 3)
                report["checks"].append(
                    {
                        "name": "Browser remove deletes the native store key",
                        "passed": removed.get("ok") is True
                        and not (profile / "store/chats/web-smoke.json").exists(),
                    }
                )
                upload = ws.ask(
                    "web:upload",
                    ["../browser note.txt", {"$bytes": base64.b64encode(b"hello from web").decode()}],
                    4,
                )
                upload_path = Path(upload.get("value", ""))
                report["checks"].append(
                    {
                        "name": "Browser upload is confined to the profile web-uploads folder",
                        "passed": upload.get("ok") is True
                        and upload_path.is_file()
                        and upload_path.parent == profile / "web-uploads"
                        and upload_path.read_bytes() == b"hello from web"
                        and upload_path.name.endswith("-browser note.txt"),
                    }
                )
                status = ws.ask("web:status", [], 5)
                report["checks"].append(
                    {
                        "name": "web:status reports the running port and LAN address",
                        "passed": status.get("ok") is True
                        and status.get("value", {}).get("running") is True
                        and status.get("value", {}).get("port") == port
                        and (
                            status.get("value", {}).get("address") is None
                            or str(status.get("value", {}).get("address")).startswith("http://")
                        ),
                    }
                )
                notify = ws.ask("notify:get", [], 6)
                quick = ws.ask("quick:get", [], 7)
                awake = ws.ask("awake:get", [], 8)
                report["checks"].append(
                    {
                        "name": "Browser reads native quick, notify and awake state",
                        "passed": notify.get("ok") is True
                        and isinstance(notify.get("value", {}).get("on"), bool)
                        and isinstance(notify.get("value", {}).get("sound"), bool)
                        and quick.get("ok") is True
                        and isinstance(quick.get("value", {}).get("shortcut"), str)
                        and awake.get("ok") is True
                        and isinstance(awake.get("value", {}).get("held"), bool),
                    }
                )
                routine_add = ws.ask(
                    "routines:add",
                    [{"text": "Web routine", "chat": "web-smoke-chat", "rule": {"kind": "daily", "time": "10:00"}}],
                    9,
                )
                routine_item = routine_add.get("value", {}).get("item", {})
                routine_list = ws.ask("routines:list", [], 10)
                routine_remove = ws.ask("routines:remove", [routine_item.get("id", "")], 11)
                saved_routines = read(profile / "store/routines.json", {})
                report["checks"].append(
                    {
                        "name": "Browser routines create, list and remove through the native service",
                        "passed": routine_add.get("ok") is True
                        and routine_item.get("text") == "Web routine"
                        and routine_item.get("chat") == "web-smoke-chat"
                        and routine_list.get("ok") is True
                        and any(item.get("id") == routine_item.get("id") for item in routine_list.get("value", []))
                        and routine_remove.get("value") == {"ok": True}
                        and saved_routines.get("items") == [],
                    }
                )
                calendar_add = ws.ask(
                    "calendar:add",
                    [{"title": "Web meeting", "date": "2026-12-21", "time": "09:00"}],
                    12,
                )
                calendar_item = calendar_add.get("value", {}).get("item", {})
                saved_calendar = read(profile / "store/calendar.json", {})
                calendar_remove = ws.ask("calendar:remove", [calendar_item.get("id", "")], 13)
                report["checks"].append(
                    {
                        "name": "Browser calendar entries validate, persist and remove",
                        "passed": calendar_add.get("ok") is True
                        and calendar_item.get("title") == "Web meeting"
                        and any(item.get("id") == calendar_item.get("id") for item in saved_calendar.get("items", []))
                        and calendar_remove.get("value") == {"ok": True}
                        and read(profile / "store/calendar.json", {}).get("items") == [],
                    }
                )
                missing_title = ws.ask("calendar:add", [{"date": "2026-12-21"}], 14)
                report["checks"].append(
                    {
                        "name": "Invalid calendar input returns the Source error code",
                        "passed": missing_title.get("ok") is True
                        and missing_title.get("value") == {"error": "title"},
                    }
                )
                restored_input = dict(calendar_item)
                restored_input["title"] = "Restored web meeting"
                calendar_restore = ws.ask("calendar:restore", [restored_input], 15)
                report["checks"].append(
                    {
                        "name": "Browser calendar restore keeps id and persists entry",
                        "passed": calendar_restore.get("ok") is True
                        and calendar_restore.get("value", {}).get("item", {}).get("id") == calendar_item.get("id")
                        and read(profile / "store/calendar.json", {}).get("items", [{}])[0].get("title") == "Restored web meeting",
                    }
                )
                rules_write = ws.ask(
                    "rules:write",
                    [[{"id": "web-rule", "name": "Web rule", "when": "PreToolUse"}]],
                    16,
                )
                rules_read = ws.ask("rules:read", [], 17)
                ws.ask("rules:log", [{"event": "PreToolUse", "rule": "web-rule"}], 18)
                rules_journal = ws.ask("rules:journal", [0], 19)
                rules_file = profile / "home/Scoria/rules.json"
                report["checks"].append(
                    {
                        "name": "Browser rules write/read/journal use the profile Rules store",
                        "passed": rules_write.get("ok") is True
                        and rules_write.get("value", {}).get("rules", [{}])[0].get("id") == "web-rule"
                        and rules_read.get("value", {}).get("file") == str(rules_file)
                        and read(rules_file, {}).get("rules", [{}])[0].get("id") == "web-rule"
                        and any(item.get("rule") == "web-rule" for item in rules_journal.get("value", [])),
                    }
                )
                cached_prices = {
                    "version": 2,
                    "at": int(time.time() * 1000),
                    "models": {"fixture/model": {"steps": [100000], "price": {"in": 1, "over": []}}},
                }
                (profile / "model-prices.json").write_text(json.dumps(cached_prices))
                steps = ws.ask("llm:steps", [], 20)
                report["checks"].append(
                    {
                        "name": "Browser llm:steps reads the cached price table",
                        "passed": steps.get("ok") is True and steps.get("value") == cached_prices,
                    }
                )
                feed_ics = "\r\n".join(
                    [
                        "BEGIN:VCALENDAR",
                        "VERSION:2.0",
                        "X-WR-CALNAME:Web Feed",
                        "BEGIN:VEVENT",
                        "UID:web-evt-1",
                        "SUMMARY:Web feed event",
                        "DTSTART:20261222T100000Z",
                        "DTEND:20261222T110000Z",
                        "END:VEVENT",
                        "END:VCALENDAR",
                        "",
                    ]
                )
                feed_url, feed_server = start_feed_server(feed_ics)
                try:
                    feed_add = ws.ask("calendar:feed", [{"url": feed_url, "tone": "green"}], 21)
                    feed_item = feed_add.get("value", {}).get("feed", {})
                    feed_get = ws.ask("calendar:get", [], 22)
                    feed_refresh = ws.ask("calendar:feed-refresh", [feed_item.get("id", "")], 23)
                    feed_remove = ws.ask("calendar:feed-remove", [feed_item.get("id", "")], 24)
                    feed_after = ws.ask("calendar:get", [], 25)
                    report["checks"].append(
                        {
                            "name": "Browser calendar feed subscribe/refresh/remove uses loopback iCalendar",
                            "passed": feed_add.get("ok") is True
                            and feed_item.get("name") == "Web Feed"
                            and len(feed_item.get("entries", [])) == 1
                            and feed_item.get("entries", [{}])[0].get("title") == "Web feed event"
                            and len(feed_get.get("value", {}).get("feeds", [{}])[0].get("entries", [])) == 1
                            and feed_refresh.get("value", {}).get("feed", {}).get("error") == ""
                            and feed_remove.get("value") == {"ok": True}
                            and feed_after.get("value", {}).get("feeds") == [],
                        }
                    )
                finally:
                    feed_server.shutdown()
                    feed_server.server_close()
                ui.shot(window, "web-access-on")
                ws.close()
                ws = None

                flow.click(977, y)
                wait(
                    lambda: (not (profile / "web-access.json").exists())
                    or read(profile / "web-access.json", {}).get("enabled") is False,
                    "Physical switch did not save the disabled choice",
                )
                try:
                    http(address, "GET", "/")
                    raise AssertionError("Server still running after physical Off")
                except OSError:
                    pass
                report["checks"].append(
                    {"name": "Physical switch Off stops the listener and persists false", "passed": True}
                )

                flow.click(977, y)
                wait(serving, "Switching Web access back on did not restart the server")
                wait(
                    lambda: read(profile / "web-access.json", {}).get("enabled") is True,
                    "Enabled choice was not saved before restart",
                )

                # Restart the real app on the same profile: the saved choice and port restore.
                ui.close(process, window, log)
                process = window = log = None
                process, window, log, profile = ui.open("basalt", "empty", profile)
                flow = Flow(ui, window)
                wait(serving, "Restart did not restore the saved web server")
                report["checks"].append(
                    {
                        "name": "Restart restores the saved web access choice and port",
                        "passed": read(profile / "web-access.json", {})
                        == {"enabled": True, "port": port},
                    }
                )
                status, headers, body = http(address, "GET", "/")
                report["checks"].append(
                    {
                        "name": "Restored server serves the app page",
                        "passed": status == 200 and b"src/i18n/i18n.js" in body,
                    }
                )
                ui.close(process, window, log)
                process = window = log = None
                wait(
                    lambda: _refused(address),
                    "Closing the app did not stop the web server",
                )
                report["checks"].append(
                    {"name": "Closing the app stops its web server", "passed": True}
                )
                report["last_settings"] = read(profile / "web-access.json", {})
            finally:
                if ws:
                    ws.close()
                if process and window and log:
                    ui.close(process, window, log)
    except BaseException as error:
        report["error"] = repr(error)
        raise
    finally:
        (output / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    failed = [check["name"] for check in report["checks"] if not check["passed"]]
    if failed:
        raise AssertionError("Failed web checks: " + "; ".join(failed))


def _refused(address):
    host, port = address.split(":")
    try:
        with socket.create_connection((host, int(port)), timeout=0.5):
            return False
    except OSError:
        return True


if __name__ == "__main__":
    main()
