#!/usr/bin/env python3
"""Physical GPUI state-flow smoke tests using isolated profiles and original WebCrypto."""

import argparse
import importlib.util
import json
from pathlib import Path
import subprocess
import time
from datetime import date
from PIL import Image, ImageOps

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("capture_native", Path(__file__).with_name("capture-native.py"))
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)


def read(path, default=None):
    return json.loads(path.read_text()) if path.exists() else default


def wait(test, label, timeout=15):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if test():
            return
        time.sleep(.05)
    raise AssertionError(label)


class Flow:
    def __init__(self, ui, report, stage):
        self.ui, self.report, self.stage = ui, report, stage
        self.process = self.window = self.log = None

    def start(self, screen="empty", profile=None):
        self.process, self.window, self.log, self.profile = self.ui.open("basalt", screen, profile)
        self.shot("ready")
        return self

    def close(self):
        if self.process:
            self.ui.close(self.process, self.window, self.log)
            self.process = None

    def click(self, x, y):
        capture.run(["xdotool", "mousemove", "--window", self.window, str(x), str(y), "click", "1"], self.ui.env)
        time.sleep(.22)

    def keys(self, *keys):
        capture.run(["xdotool", "key", "--clearmodifiers", *keys], self.ui.env)
        time.sleep(.2)

    def text(self, text):
        capture.run(["xdotool", "type", "--clearmodifiers", "--delay", "8", text], self.ui.env)
        time.sleep(.3)

    def replace(self, x, y, text):
        self.click(x, y)
        self.keys("ctrl+a")
        self.text(text)

    def multiline(self, text):
        for index, line in enumerate(text.splitlines()):
            if index:
                self.keys("shift+Return")
            self.text(line)

    def scroll(self, direction, count=15):
        capture.run(["xdotool", "mousemove", "--window", self.window, "1100", "650", "click", "--repeat", str(count), "--delay", "15", "5" if direction == "down" else "4"], self.ui.env)
        time.sleep(.4)

    def shot(self, name):
        return self.ui.shot(self.window, f"state-{self.stage}-{name}")

    def ocr(self, name="wait"):
        file = self.ui.output / self.shot(name)
        original = subprocess.run(["tesseract", str(file), "stdout", "--psm", "11"], text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True).stdout
        # Sparse OCR can omit a dark modal. Read a high-contrast observation too;
        # the real capture remains untouched and is the reviewable evidence.
        observed = self.ui.temporary / "ocr-observation.png"
        with Image.open(file) as image:
            ImageOps.invert(image.convert("L")).point(lambda p: 255 if p > 170 else 0).save(observed)
        contrast = subprocess.run(["tesseract", str(observed), "stdout", "--psm", "6"], text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True).stdout
        return original + "\n" + contrast

    def expect_text(self, text, label, timeout=25):
        deadline = time.monotonic() + timeout
        last = ""
        while time.monotonic() < deadline:
            last = self.ocr()
            if text.casefold() in last.casefold():
                self.check(label, True)
                return last
            time.sleep(.3)
        raise AssertionError(f"{label}: {text!r} not visible; OCR={last!r}")

    def check(self, name, passed, evidence=None):
        item = {"stage": self.stage, "name": name, "passed": bool(passed)}
        if evidence is not None:
            item["evidence"] = evidence
        self.report["checks"].append(item)
        if not passed:
            raise AssertionError(name)


def calendar_flow(ui, report, probe):
    f = Flow(ui, report, "calendar").start("calendar")
    store = f.profile / "store/calendar.json"
    entries = lambda: read(store, {}).get("items", [])
    try:
        f.click(1226, 97)
        f.shot("new-entry")
        if probe:
            f.scroll("down")
            f.shot("editor-bottom")
            return
        f.replace(600, 170, "Native calendar creation")
        f.scroll("down")
        f.shot("editor-bottom")
        f.click(300, 780)
        wait(lambda: any(item["title"] == "Native calendar creation" for item in entries()), "Calendar creation did not persist")
        f.check("Physical calendar create saves original calendar store", True)
        f.shot("created")
        f.click(1150, 242)
        f.scroll("up")
        f.replace(600, 170, "Native calendar edited")
        f.scroll("down")
        f.click(300, 780)
        wait(lambda: any(item["title"] == "Native calendar edited" for item in entries()), "Calendar edit did not persist")
        f.check("Physical calendar edit updates saved entry", True)
        f.shot("edited")
        # Cancel must retain the exact saved content, including the entry id.
        before = read(store)
        f.click(1150, 242)
        f.scroll("up")
        f.replace(600, 170, "This change must be discarded")
        f.scroll("down")
        f.click(365, 780)
        f.expect_text("Native calendar edited", "Calendar cancel returns to saved entry")
        f.check("Calendar cancel does not modify saved data", read(store) == before)
        f.shot("cancelled")
        f.click(1150, 242)
        f.scroll("down")
        f.click(430, 780)
        wait(lambda: not entries(), "Calendar delete did not persist")
        f.check("Physical calendar delete removes saved entry", True)
        f.shot("deleted")
        ics = "\n".join(["BEGIN:VCALENDAR","VERSION:2.0","BEGIN:VEVENT","UID:physical-native-import-1","DTSTART;VALUE=DATE:20261215","SUMMARY:Physical imported event","END:VEVENT","END:VCALENDAR"])
        f.click(1184, 97)
        f.click(600, 200)
        f.multiline(ics)
        f.shot("icalendar-input")
        f.click(300, 507)
        wait(lambda: any(item["title"] == "Physical imported event" for item in entries()), "Physical iCalendar import did not persist")
        f.check("Physical iCalendar import saves parsed event", True)
        f.shot("icalendar-imported")
        f.click(1184, 97)
        f.click(600, 200)
        f.keys("ctrl+a")
        f.multiline(ics)
        changed = store.stat().st_mtime_ns
        f.click(300, 507)
        wait(lambda: store.stat().st_mtime_ns != changed, "Duplicate import never reached calendar storage")
        f.check("Duplicate physical iCalendar import retains one event", len(entries()) == 1)
        before = read(store)
        f.click(1184, 97)
        f.click(600, 200)
        f.keys("ctrl+a")
        f.text("Cancelled import must never replace the calendar")
        # Under headless no-session-bus, clicking Choose .ics shows an error banner that shifts Back down.
        import csv as _csv, io as _io
        _shot = f.ui.output / f.shot("find-back")
        _tsv = subprocess.run(["tesseract", str(_shot), "stdout", "--psm", "11", "tsv"], text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True).stdout
        _backs = [w for w in _csv.DictReader(_io.StringIO(_tsv), delimiter="\t", quoting=_csv.QUOTE_NONE) if w["text"].strip() == "Back" and int(w["left"]) >= 400]
        if _backs:
            _b = _backs[-1]
            f.click(int(_b["left"]) + int(_b["width"]) // 2, int(_b["top"]) + int(_b["height"]) // 2)
        else:
            f.click(532, 507)
        f.expect_text("Today", "Calendar import Back exits import form")
        f.check("Cancelled iCalendar import keeps saved calendar unchanged", read(store) == before)
        f.shot("icalendar-cancelled")
    finally:
        f.close()


def notes_flow(ui, report, probe):
    f = Flow(ui, report, "notes").start("conversation")
    try:
        f.click(328, 32)
        f.click(797, 41)
        f.shot("new-note")
        if probe:
            return
        f.click(500, 150)
        f.text("Native note first version")
        notes = lambda: list((f.profile / "store/notes").glob("*.json"))
        wait(lambda: bool(notes()) and read(notes()[0])["items"][0]["text"] == "Native note first version", "New native note text was not saved")
        note_file = notes()[0]
        body = lambda: read(note_file)
        f.check("Physical new note saves per-chat original notes schema", True)
        f.replace(500, 150, "Native note edited")
        wait(lambda: body()["items"][0]["text"] == "Native note edited", "Note edit was not saved")
        f.check("Physical note edit updates saved text", True)
        import csv as _csv, io as _io
        _shot = f.ui.output / f.shot("find-pin")
        _tsv = subprocess.run(["tesseract", str(_shot), "stdout", "--psm", "11", "tsv"], text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True).stdout
        _pins = [w for w in _csv.DictReader(_io.StringIO(_tsv), delimiter="\t", quoting=_csv.QUOTE_NONE) if w["text"].strip() == "Pin" and int(w["left"]) >= 350]
        if _pins:
            _p = _pins[-1]
            f.click(int(_p["left"]) + int(_p["width"]) // 2, int(_p["top"]) + int(_p["height"]) // 2)
        else:
            f.click(453, 430)
        wait(lambda: body()["items"][0].get("pinned") is True, "Note pin did not persist")
        f.check("Physical note pin persists", True)
        f.click(385, 430)
        wait(lambda: body()["items"][0].get("done") is True, "Note done did not persist")
        f.check("Physical note done persists", True)
        f.shot("edited-pinned-done")
        f.click(510, 430)
        f.check("First delete click asks for confirmation", len(body()["items"]) == 1)
        f.shot("delete-confirmation")
        f.click(585, 430)
        wait(lambda: not body()["items"], "Note delete confirmation did not persist")
        f.check("Physical note delete confirmation removes note", True)
        f.shot("deleted")
    finally:
        f.close()


def calendar_compat_flow(ui, report, probe):
    profile = ui.temporary / "calendar-compat-profile"
    (profile / "store").mkdir(parents=True)
    today = date.today()
    rule = {"freq":"weekly","interval":2,"count":6,"byday":[{"n":0,"day":(today.weekday()+1)%7}]}
    zone = {"id":"Public custom zone","observances":[{"start":{"y":2020,"m":1,"d":1,"h":0,"mi":0},"from":0,"to":90}]}
    item = {"id":"complex-calendar","title":"Complex recurrence","kind":"event","date":today.isoformat(),"time":None,"dur":60,"days":1,"zone":zone,"rule":rule,"exdates":["2030-01-01"],"moved":{},"done":False,"doneKeys":[],"priority":0,"by":"user","created":0,"updated":0}
    store = profile / "store/calendar.json"
    store.write_text(json.dumps({"items":[item],"tags":[],"feeds":[],"sent":{},"snoozed":[]}))
    f = Flow(ui, report, "calendar-compat").start("calendar",profile)
    try:
        f.click(1150,242)
        f.shot("original-recurrence-editor")
        if probe:
            return
        f.replace(600,170,"Complex title changed")
        f.scroll("down")
        f.click(300,780)
        wait(lambda:read(store)["items"][0]["title"]=="Complex title changed","Complex event title edit did not persist")
        saved=read(store)["items"][0]
        evidence={"before_rule":rule,"after_rule":saved.get("rule"),"before_zone":zone,"after_zone":saved.get("zone")}
        (ui.output / "calendar-compat-observed.json").write_text(json.dumps(evidence,indent=2)+'\n')
        f.shot("after-title-only-save")
        f.check("Title-only edit retains complete recurrence rule",all(saved.get("rule",{}).get(key)==value for key,value in rule.items()),evidence)
        f.check("Title-only edit retains structured custom time zone",saved.get("zone")==zone)
        f.check("Title-only edit retains recurrence exclusions",saved.get("exdates")==item["exdates"])
    finally:
        f.close()


def original_crypto(ui):
    script = ui.temporary / "original-crypto.cjs"
    script.write_text(r"""'use strict';
const fs=require('node:fs'),vm=require('node:vm'),{webcrypto}=require('node:crypto');
(async()=>{
 const context={window:{},crypto:webcrypto,TextEncoder,TextDecoder,btoa,atob};
 vm.runInNewContext(fs.readFileSync(process.argv[2],'utf8'),context);
 const c=context.window.ChatLock, mode=process.argv[3], fixtureFile=process.argv[4];
 if(mode==='seed') {
  const password='native-public-passphrase-2026',salt=c.salt(),key=await c.derive(password,salt);
  const value={version:1,messages:[{role:'user',text:'Original protected body',content:'Original protected body'}],tokens:42};
  const lock={version:1,salt,iterations:c.ITERATIONS,title:await c.seal(key,{title:'Private ASCII chat'})};
  const fixture={password,lock,value,chat:{version:1,sealed:await c.seal(key,value)}};
  fs.writeFileSync(fixtureFile,JSON.stringify(fixture,null,2)+'\n');
 } else {
  const fixture=JSON.parse(fs.readFileSync(fixtureFile,'utf8')),key=await c.derive(fixture.password,fixture.lock.salt,fixture.lock.iterations);
  const stored=JSON.parse(fs.readFileSync(process.argv[5],'utf8'));
  console.log(JSON.stringify(await c.open(key,stored.sealed)));
 }
})().catch(error=>{console.error(error);process.exitCode=1});
""")
    return script


def protected_flow(ui, report, probe):
    fixture_file = ui.output / "public-original-webcrypto-fixture.json"
    script = original_crypto(ui)
    original = ROOT / "src/chat/chat-lock.js"
    capture.run(["node", str(script), str(original), "seed", str(fixture_file)], ui.env)
    fixture = read(fixture_file)
    profile = ui.temporary / "protected-profile"
    (profile / "store/chats").mkdir(parents=True)
    chat_id = "protected-native-smoke"
    workspace = ui.temporary / "protected-workspace"
    workspace.mkdir()
    index = {"version":1,"folders":[],"chats":[{"id":chat_id,"title":"Protected chat","folder":str(workspace),"created":0,"updated":0,"lock":fixture["lock"]}],"home":{"collapsed":False}}
    (profile / "store/index.json").write_text(json.dumps(index))
    chat_file = profile / f"store/chats/{chat_id}.json"
    chat_file.write_text(json.dumps(fixture["chat"]))
    initial = chat_file.read_bytes()
    f = Flow(ui, report, "protected").start("empty", profile)
    decrypt = lambda file: json.loads(capture.run(["node",str(script),str(original),"open",str(fixture_file),str(file)],ui.env).stdout)
    try:
        import importlib.util
        spec = importlib.util.spec_from_file_location("protected_controls", Path(__file__).with_name("smoke-native-controls.py"))
        controls = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(controls)
        controls.open_saved_chat(f, chat_id)
        f.shot("unlock-prompt")
        if probe:
            return
        f.replace(600, 435, "intentionally-wrong")
        f.keys("Return")
        f.expect_text("Incorrect password", "Wrong password is visibly rejected")
        f.check("Wrong password leaves encrypted chat untouched", chat_file.read_bytes() == initial)
        f.shot("wrong-password")
        f.replace(600, 425, fixture["password"])
        f.keys("Return")
        f.expect_text("Private ASCII chat", "Exact original WebCrypto fixture unlocks physically")
        f.shot("unlocked")
        # Add a protected note to exercise actual native encrypted saves.
        f.click(328, 32)
        f.click(797, 41)
        f.click(500, 150)
        f.text("Protected note from physical keyboard")
        note_file = profile / f"store/notes/{chat_id}.json"
        wait(lambda: note_file.exists() and "sealed" in read(note_file), "Protected note was not sealed")
        wait(lambda: decrypt(note_file).get("items", [{}])[0].get("text") == "Protected note from physical keyboard", "Original WebCrypto cannot read native protected note")
        f.check("Protected native note is sealed and original WebCrypto decrypts it", True)
        f.shot("sealed-note")
        f.keys("Escape")
        # Menu height changes as native message actions are ported; locate the
        # actual action instead of relying on its former screen coordinate.
        import importlib.util
        spec = importlib.util.spec_from_file_location("relock_controls", Path(__file__).with_name("smoke-native-controls.py"))
        controls = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(controls)
        controls.open_chat_menu(f, chat_id, row_word="Private")
        f.shot("relock-menu")
        controls.click_word(f, "Lock", last=True, min_x=300)
        f.expect_text("Ask anything", "Physical Lock chat returns to empty conversation")
        wait(lambda: chat_file.read_bytes() != initial, "Relock did not write native encrypted conversation")
        saved = read(chat_file)
        f.check("Relock saves only encrypted conversation payload", "sealed" in saved and "messages" not in saved)
        f.check("Original WebCrypto decrypts native re-sealed conversation", decrypt(chat_file)["messages"] == fixture["value"]["messages"])
        f.check("Public private body is absent from sealed files", b"Original protected body" not in chat_file.read_bytes() and b"Protected note from physical keyboard" not in note_file.read_bytes())
        f.shot("relocked")
        controls.open_saved_chat(f, chat_id)
        f.expect_text("Unlock chat", "Relocked chat asks for password again")
        f.shot("requires-password-again")
        f.replace(600, 435, fixture["password"])
        f.keys("Return")
        f.expect_text("Private ASCII chat", "Relocked original chat unlocks again")
        f.click(328, 32)
        f.expect_text("Protected note", "Protected notes reload through native decryption after relock")
        f.shot("note-reloaded-after-relock")
        f.close()
        f.start("empty", profile)
        controls.open_saved_chat(f, chat_id)
        f.expect_text("Unlock chat", "Application restart drops protected chat unlock key")
        f.check("Password is absent from every isolated profile JSON file", all(fixture["password"].encode() not in file.read_bytes() for file in profile.rglob("*.json")))
        f.shot("password-required-after-restart")
        report["protected_store"] = {"chat":saved,"notes":read(note_file),"index":read(profile/'store/index.json')}
    finally:
        f.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=ROOT / "rust/app/target/debug/scoria")
    parser.add_argument("--output", type=Path, default=ROOT / "rust/visual/native/state-smoke")
    parser.add_argument("--stages", default="calendar,notes,protected,calendar-compat")
    parser.add_argument("--probe", action="store_true")
    args = parser.parse_args()
    report = {"checks":[],"errors":[],"probe":args.probe}
    with capture.NativeCapture(args.binary,args.output,software=True) as ui:
        report["binary_sha256"] = ui.binary_sha256
        for stage in args.stages.split(","):
            try:
                {"calendar":calendar_flow,"notes":notes_flow,"protected":protected_flow,"calendar-compat":calendar_compat_flow}[stage](ui,report,args.probe)
            except BaseException as error:
                report["errors"].append({"stage":stage,"error":repr(error)})
            (args.output / "state-smoke-report.json").write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps(report,indent=2))
    return 1 if report["errors"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
