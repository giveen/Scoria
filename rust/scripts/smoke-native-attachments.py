#!/usr/bin/env python3
"""Real isolated GTK picker/X11 drag -> GPUI reader -> loopback model -> reload."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import select
import signal
import shutil
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from PIL import Image, ImageDraw, ImageOps

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("capture_native", Path(__file__).with_name("capture-native.py"))
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)

XDND_SOURCE = r'''
#include <X11/Xlib.h>
#include <X11/Xatom.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static Display *d; static Window source,target; static Atom enter,position,drop,selection,uri,copy;
static char payload[65536]; static int dragging=0,entered=0;
static void send_message(Atom type,long a,long b,long c,long e){
 XEvent event; memset(&event,0,sizeof(event)); event.xclient.type=ClientMessage;
 event.xclient.window=target;event.xclient.message_type=type;event.xclient.format=32;
 event.xclient.data.l[0]=source;event.xclient.data.l[1]=a;event.xclient.data.l[2]=b;event.xclient.data.l[3]=c;event.xclient.data.l[4]=e;
 XSendEvent(d,target,False,NoEventMask,&event);XFlush(d);
}
int main(int argc,char **argv){
 if(argc!=3)return 2;d=XOpenDisplay(NULL);if(!d)return 3;target=strtoul(argv[1],NULL,0);
 source=XCreateSimpleWindow(d,DefaultRootWindow(d),1300,100,280,150,1,0x89939d,0x253442);
 XStoreName(d,source,"SCORIA_ATTACHMENT_SOURCE");XSelectInput(d,source,ExposureMask|ButtonPressMask|ButtonReleaseMask|PointerMotionMask);
 enter=XInternAtom(d,"XdndEnter",False);position=XInternAtom(d,"XdndPosition",False);drop=XInternAtom(d,"XdndDrop",False);
 selection=XInternAtom(d,"XdndSelection",False);uri=XInternAtom(d,"text/uri-list",False);copy=XInternAtom(d,"XdndActionCopy",False);
 XMapWindow(d,source);XFlush(d);printf("READY %lu\n",source);fflush(stdout);
 for(;;){XEvent event;XNextEvent(d,&event);
  if(event.type==Expose){GC gc=XCreateGC(d,source,0,NULL);XSetForeground(d,gc,0xffffff);XDrawString(d,source,gc,18,45,"Drag these isolated test files",30);XDrawString(d,source,gc,18,75,"into the Scoria composer",24);XFreeGC(d,gc);}
  else if(event.type==ButtonPress){FILE *f=fopen(argv[2],"rb");if(!f)return 4;size_t n=fread(payload,1,sizeof(payload)-1,f);payload[n]=0;fclose(f);
   dragging=1;entered=0;XSetSelectionOwner(d,selection,source,event.xbutton.time);
   XGrabPointer(d,source,False,PointerMotionMask|ButtonReleaseMask,GrabModeAsync,GrabModeAsync,None,None,event.xbutton.time);XFlush(d);}
  else if(event.type==MotionNotify&&dragging){if(!entered){send_message(enter,5L<<24,uri,0,0);entered=1;}
   long point=((event.xmotion.x_root&0xffff)<<16)|(event.xmotion.y_root&0xffff);send_message(position,0,point,event.xmotion.time,copy);}
  else if(event.type==ButtonRelease&&dragging){if(entered)send_message(drop,0,event.xbutton.time,0,0);dragging=0;XUngrabPointer(d,event.xbutton.time);XFlush(d);printf("PHYSICAL_DROP\n");fflush(stdout);}
  else if(event.type==SelectionRequest){XSelectionRequestEvent *r=&event.xselectionrequest;Atom property=r->property?r->property:r->target;
   XChangeProperty(d,r->requestor,property,r->target,8,PropModeReplace,(unsigned char*)payload,strlen(payload));
   XEvent answer;memset(&answer,0,sizeof(answer));answer.xselection.type=SelectionNotify;answer.xselection.display=d;answer.xselection.requestor=r->requestor;
   answer.xselection.selection=r->selection;answer.xselection.target=r->target;answer.xselection.property=property;answer.xselection.time=r->time;
   XSendEvent(d,r->requestor,False,NoEventMask,&answer);XFlush(d);printf("URI_SELECTION_DELIVERED\n");fflush(stdout);}
  else if(event.type==ClientMessage){char *name=XGetAtomName(d,event.xclient.message_type);printf("REPLY %s\n",name?name:"unknown");if(name)XFree(name);fflush(stdout);}
 }
}
'''


class Peer(BaseHTTPRequestHandler):
    requests = []

    def log_message(self, *_):
        pass

    def do_POST(self):
        self.requests.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
        reply = json.dumps({"choices":[{"message":{"content":"Native attachment answer"},"finish_reason":"stop"}],"usage":{"total_tokens":5}}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)


def wait(condition, label, timeout=20):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if condition():
            return
        time.sleep(.05)
    raise AssertionError(label)


def terminate(process):
    if process and process.poll() is None:
        os.killpg(process.pid,signal.SIGTERM)
        try:
            process.wait(timeout=3)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid,signal.SIGKILL)
            process.wait()


def pdf_fixture(path):
    text = "BT /F1 14 Tf 30 100 Td (SLOW_ATTACHMENT_SENTINEL) Tj ET"
    objects = ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 140] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>", "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>", f"<< /Length {len(text)} >>\nstream\n{text}\nendstream"]
    data = b"%PDF-1.4\n"
    offsets = [0]
    for index, obj in enumerate(objects, 1):
        offsets.append(len(data))
        data += f"{index} 0 obj\n{obj}\nendobj\n".encode()
    start = len(data)
    data += f"xref\n0 {len(objects)+1}\n0000000000 65535 f \n".encode()
    data += b"".join(f"{offset:010} 00000 n \n".encode() for offset in offsets[1:])
    data += f"trailer\n<< /Size {len(objects)+1} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n".encode()
    path.write_bytes(data)


class Smoke:
    def __init__(self, ui, report):
        self.ui, self.report = ui, report
        self.process = self.window = self.log = None
        self.children = []
        self.logs = []

    def check(self, name, passed):
        self.report["checks"].append({"name":name,"passed":bool(passed)})
        if not passed:
            raise AssertionError(name)

    def shot(self, name):
        return self.ui.shot(self.window, f"attachments-{name}")

    def ocr(self):
        file = self.ui.output / self.shot("observation")
        observed = self.ui.temporary / "ocr.png"
        with Image.open(file) as image:
            ImageOps.invert(image.convert("L")).point(lambda p:255 if p>170 else 0).save(observed)
        text=subprocess.run(["tesseract",str(observed),"stdout","--psm","6"],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout
        (self.ui.output/"last-observed-ocr.txt").write_text(text)
        return text

    def click(self, x, y):
        capture.run(["xdotool","mousemove","--window",self.window,str(x),str(y),"click","1"],self.ui.env)
        time.sleep(.2)

    def key(self, *keys):
        capture.run(["xdotool","key","--clearmodifiers",*keys],self.ui.env)
        time.sleep(.2)

    def text(self, text):
        capture.run(["xdotool","type","--clearmodifiers","--delay","8",text],self.ui.env)
        time.sleep(.3)

    def child(self, arguments, name, stdout=None):
        log = (self.ui.output / name).open("w")
        self.logs.append(log)
        process = subprocess.Popen(arguments,env=self.ui.env,stdout=stdout or log,stderr=log,start_new_session=True)
        self.children.append(process)
        return process

    def isolate_portals(self):
        for variable, directory in [("XDG_CONFIG_HOME","config"),("XDG_DATA_HOME","data"),("XDG_RUNTIME_DIR","runtime")]:
            folder = self.ui.temporary / directory
            folder.mkdir(mode=0o700)
            self.ui.env[variable] = str(folder)
        self.ui.env["GSETTINGS_BACKEND"] = "memory"
        self.ui.env["GDK_BACKEND"] = "x11"
        self.ui.env["XDG_CURRENT_DESKTOP"] = "ScoriaTest"
        config = Path(self.ui.env["XDG_CONFIG_HOME"]) / "xdg-desktop-portal"
        config.mkdir()
        (config / "portals.conf").write_text("[preferred]\ndefault=gtk\norg.freedesktop.impl.portal.FileChooser=gtk\n")
        bus = self.child(["dbus-daemon","--session","--nofork","--print-address=1"],"private-dbus.log",subprocess.PIPE)
        if not select.select([bus.stdout],[],[],5)[0]:
            raise RuntimeError("Private D-Bus did not start")
        self.ui.env["DBUS_SESSION_BUS_ADDRESS"] = bus.stdout.readline().decode().strip()
        self.ui.env.pop("DBUS_STARTER_ADDRESS",None)
        self.ui.env.pop("DBUS_STARTER_BUS_TYPE",None)
        self.child(["/usr/libexec/xdg-desktop-portal-gtk"],"gtk-portal.log")
        self.child(["/usr/libexec/xdg-desktop-portal"],"desktop-portal.log")
        def ready():
            result=capture.run(["gdbus","call","--session","--dest","org.freedesktop.DBus","--object-path","/org/freedesktop/DBus","--method","org.freedesktop.DBus.NameHasOwner","org.freedesktop.portal.Desktop"],self.ui.env,check=False)
            return "true" in result.stdout
        wait(ready,"Isolated GTK portal did not become ready")
        self.report["portal_isolation"] = {"private_bus":True,"private_x11":self.ui.env["DISPLAY"],"xdg_config_data_runtime_cache_isolated":True,"gtk_backend":"/usr/libexec/xdg-desktop-portal-gtk"}

    def start(self, profile):
        self.process,self.window,self.log,_=self.ui.open("basalt","empty",profile)
        actual=capture.run(["xdotool","getwindowpid",self.window],self.ui.env,check=False)
        self.report.setdefault("window_lifetimes",[]).append({"pid":self.process.pid,"window":self.window,"window_pid":actual.stdout.strip(),"exit_after_open":self.process.poll()})

    def restart(self, profile):
        # The reply and attachment records were verified on disk already. Use a
        # process termination for this persistence test, keeping old portal/XDND
        # keyboard events out of the next application's event queue.
        if getattr(self,"source",None):
            terminate(self.source)
            self.source=None
        self.process.terminate()
        self.process.wait(timeout=5)
        self.log.close()
        self.process=None
        capture.run(["xdotool","keyup","Control_L","Control_R","Shift_L","Shift_R","Alt_L","Alt_R","q"],self.ui.env,check=False)
        self.start(profile)

    def close(self):
        if self.process:
            self.ui.close(self.process,self.window,self.log)
            self.process=None
        if getattr(self,"source",None):
            terminate(self.source)
            self.source=None

    def picker(self, path=None, y=536, open_picker=True):
        if open_picker:
            self.click(450,y)
        found = ""
        def locate():
            nonlocal found
            result=capture.run(["xdotool","search","--onlyvisible","--name","^Open File$"],self.ui.env,check=False)
            if result.returncode==0 and result.stdout.strip():
                found=result.stdout.strip().splitlines()[-1]
                return True
            return False
        wait(locate,"Real GTK picker never opened",timeout=15)
        capture.run(["import","-window","root",str(self.ui.output/"isolated-native-picker.png")],self.ui.env)
        capture.run(["xdotool","windowfocus","--sync",found],self.ui.env)
        if path:
            self.key("ctrl+l")
            self.text(str(path))
            self.key("Return")
        else:
            self.key("Escape")
        wait(lambda:not locate(),"Picker did not close")
        capture.run(["xdotool","windowfocus","--sync",self.window],self.ui.env)

    def start_drag_source(self):
        source=self.ui.temporary/"xdnd-source.c"
        source.write_text(XDND_SOURCE)
        binary=self.ui.temporary/"xdnd-source"
        capture.run(["cc",str(source),"-o",str(binary),"-lX11"],self.ui.env)
        self.uris=self.ui.temporary/"drop-uris.txt"
        self.uris.write_text("")
        self.source=self.child([str(binary),self.window,str(self.uris)],"xdnd-source.log")
        wait(lambda:capture.run(["xdotool","search","--onlyvisible","--name","^SCORIA_ATTACHMENT_SOURCE$"],self.ui.env,check=False).returncode==0,"Physical file source window did not appear")

    def drop(self, paths, y=500, x=650):
        self.uris.write_text("\r\n".join(path.resolve().as_uri() for path in paths)+"\r\n")
        capture.run(["xdotool","mousemove","1400","150","mousedown","1"],self.ui.env)
        time.sleep(.1)
        capture.run(["xdotool","mousemove",str(x),str(y)],self.ui.env)
        time.sleep(.6)
        capture.run(["xdotool","mouseup","1"],self.ui.env)
        capture.run(["xdotool","windowfocus","--sync",self.window],self.ui.env)
        time.sleep(.1)

    def cleanup(self):
        self.close()
        for process in reversed(self.children):
            terminate(process)
        for log in self.logs:
            log.close()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,default=ROOT/"rust/app/target/debug/scoria")
    parser.add_argument("--output",type=Path,default=ROOT/"rust/visual/native/attachments-smoke")
    parser.add_argument("--probe",action="store_true")
    parser.add_argument("--footer-probe",action="store_true",help="Isolate drop hit testing in an existing conversation without restarting")
    args=parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=True)
    report={"checks":[],"error":None,"probe":args.probe,"footer_probe":args.footer_probe,"interaction":"Physical xdotool input on private Xvfb; real GTK portal and native XDND file-source fixture"}
    Peer.requests=[]
    peer=ThreadingHTTPServer(("127.0.0.1",0),Peer)
    threading.Thread(target=peer.serve_forever,daemon=True).start()
    try:
        with capture.NativeCapture(args.binary,args.output,software=True) as ui:
            report["binary_sha256"]=ui.binary_sha256
            f=Smoke(ui,report)
            try:
                f.isolate_portals()
                profile=ui.temporary/"profile"
                workspace=ui.temporary/"workspace";workspace.mkdir()
                files=ui.temporary/"files";files.mkdir()
                removable=files/"remove.txt";removable.write_text("REMOVED_ATTACHMENT_MUST_NOT_REACH_MODEL")
                document=files/"proof.txt";document.write_text("NATIVE_ATTACHMENT_TEXT_SENTINEL_2026")
                picture=files/"proof.png"
                image=Image.new("RGB",(96,64),"#244966")
                ImageDraw.Draw(image).rectangle((8,8,88,56),fill="#ff7a3d")
                image.save(picture)
                slow=files/"slow.pdf";pdf_fixture(slow)
                # Force one public fixture through a slow *real* converter, so a
                # physical chat switch occurs while its background read is active.
                # No application code or host executable is replaced.
                real_pdf=shutil.which("pdftotext")
                if not real_pdf:
                    raise RuntimeError("pdftotext is required for the stale-loading check")
                helper_bin=ui.temporary/"reader-bin";helper_bin.mkdir()
                reader_started=ui.temporary/"slow-reader-started"
                reader_done=ui.temporary/"slow-reader-done"
                wrapper=helper_bin/"pdftotext"
                wrapper.write_text("#!/usr/bin/python3\nimport pathlib,subprocess,sys,time\nslow=any(arg.endswith('/slow.pdf') for arg in sys.argv[1:])\nif slow:\n pathlib.Path("+repr(str(reader_started))+").touch()\n time.sleep(2)\nresult=subprocess.run(["+repr(real_pdf)+",*sys.argv[1:]])\nif slow: pathlib.Path("+repr(str(reader_done))+").touch()\nsys.exit(result.returncode)\n")
                wrapper.chmod(0o755)
                ui.env["PATH"]=str(helper_bin)+os.pathsep+ui.env["PATH"]
                report["reader_delay_fixture"]="Only slow.pdf is delayed two seconds before invoking the installed real pdftotext converter, via this application's isolated PATH."
                (profile/"store/providers").mkdir(parents=True)
                (profile/"store/native-preferences.json").write_text(json.dumps({"provider":"custom","model":"attachment-model","workspace":str(workspace),"mode":"ask"}))
                (profile/"store/providers/custom.json").write_text(json.dumps({"id":"custom","name":"Attachment mock","base_url":f"http://127.0.0.1:{peer.server_port}","model":"attachment-model","kind":"openai"}))
                f.start(profile)
                f.click(650,500);f.text("Review native files")
                f.picker()
                f.check("Cancelling the real native picker leaves the draft unchanged","Review native files" in f.ocr() and not Peer.requests)
                f.picker(removable)
                wait(lambda:"remove.txt" in f.ocr(),"Picker selection never reached native attachment chip")
                f.check("Real GTK picker loads a selected local file into native composer",True)
                f.shot("picker-file-loaded")
                if args.probe:
                    return 0
                # A real click on the chip's remove button; transport assertions below
                # prove the removed contents never reach the provider.
                f.click(500,474)
                f.check("Physical attachment-chip remove action clears the selected file","remove.txt" not in f.ocr())
                f.shot("chip-removed")
                f.start_drag_source()
                f.drop([document,picture])
                def both_files():
                    text=f.ocr().lower()
                    return text.count("proof")>=2 and text.count("ready")>=2
                wait(both_files,"Physical XDND drop did not produce both native chips")
                f.check("Physical native file drop loads text and image chips",True)
                f.shot("two-files-ready")
                # Chip removal is keyboard-focusable; explicitly return focus to
                # the native text field before submitting the prepared message.
                f.click(650,537)
                f.key("Return")
                wait(lambda:len(Peer.requests)==1,"Dropped attachments never reached model transport")
                chats=lambda:list((profile/"store/chats").glob("*.json"))
                wait(lambda:any("Native attachment answer" in path.read_text() for path in chats()),"Attachment conversation was not saved")
                request=Peer.requests[0]
                user=next(message for message in request["messages"] if message["role"]=="user")
                wire=json.dumps(user)
                f.check("Provider receives extracted text from dropped document","NATIVE_ATTACHMENT_TEXT_SENTINEL_2026" in wire)
                f.check("Provider receives dropped image in image_url content",any(part.get("type")=="image_url" and part["image_url"]["url"].startswith("data:image/") for part in user["content"]))
                f.check("Removed attachment content never reaches model","REMOVED_ATTACHMENT_MUST_NOT_REACH_MODEL" not in json.dumps(request))
                saved=next(json.loads(path.read_text()) for path in chats() if "Native attachment answer" in path.read_text())
                f.check("Saved conversation retains both attachment records",{item["name"] for item in saved["messages"][0]["attachments"]}=={"proof.txt","proof.png"})
                f.shot("sent-and-saved")
                if args.footer_probe:
                    footer=files/"footer.txt";footer.write_text("PUBLIC_FOOTER_DROP_SENTINEL")
                    f.drop([footer],y=750)
                    time.sleep(.6)
                    f.shot("footer-drop-input")
                    hit="footer" in f.ocr().lower()
                    report["footer_drop_over_input"]=hit
                    if not hit:
                        f.drop([footer],y=750,x=430)
                        time.sleep(.6)
                        f.shot("footer-drop-padding")
                        hit="footer" in f.ocr().lower()
                        report["footer_drop_over_padding"]=hit
                    f.check("Existing-conversation footer accepts physical native file drop",hit)
                    return 0
                document.unlink();picture.unlink()
                f.restart(profile)
                f.shot("restarted-before-open")
                f.click(120,260)
                f.shot("restarted-chat-opened")
                f.click(650,750);f.text("Continue after reload")
                f.shot("reload-message-before-enter")
                f.key("Return")
                f.shot("reload-after-enter")
                wait(lambda:len(Peer.requests)==2,"Reloaded conversation did not reach model")
                prior=next(message for message in Peer.requests[1]["messages"] if message["role"]=="user")
                f.check("Reload reconstructs text and image context after original files are removed",prior["content"]==user["content"])
                f.shot("reloaded-attachments")
                wait(lambda:any(sum(message.get("role")=="assistant" for message in json.loads(path.read_text())["messages"])>=2 for path in chats()),"Reloaded model reply was not saved")
                f.picker(slow,y=786)
                wait(reader_started.exists,"Slow native attachment background reader never started")
                f.shot("background-file-loading")
                f.click(650,750)
                f.key("Return")
                f.check("Sending waits for active attachment loading",len(Peer.requests)==2)
                f.key("ctrl+n")
                wait(reader_done.exists,"Real delayed attachment converter never finished")
                time.sleep(1)
                f.shot("new-chat-after-stale-reader")
                # Ctrl+N keeps the native composer focused. A preceding status
                # banner changes vertical centering, so keep keyboard focus rather
                # than clicking a coordinate from the earlier empty layout.
                f.text("Fresh chat without stale files")
                f.shot("fresh-message-before-enter")
                f.key("Return")
                wait(lambda:len(Peer.requests)==3,"Fresh chat after loading cancellation did not reach model")
                fresh=[message for message in Peer.requests[2]["messages"] if message["role"]=="user"]
                f.check("Late background attachment cannot cross into a new chat",len(fresh)==1 and fresh[0]["content"]=="Fresh chat without stale files")
                f.check("Fresh model request excludes dropped PDF and earlier attachment contents","slow.pdf" not in json.dumps(Peer.requests[2]) and "NATIVE_ATTACHMENT_TEXT_SENTINEL_2026" not in json.dumps(Peer.requests[2]) and "data:image/" not in json.dumps(Peer.requests[2]))
                f.shot("fresh-chat-no-stale-files")
                report["requests"]=Peer.requests
            except BaseException:
                report["requests"]=Peer.requests
                report["process_exit_code"]=f.process.poll() if f.process else None
                if f.process and f.process.poll() is None:
                    try:
                        f.shot("failure")
                        report["failure_ocr"]=f.ocr()
                    except BaseException as observation_error:
                        report["observation_error"]=repr(observation_error)
                raise
            finally:
                f.cleanup()
    except BaseException as error:
        report["error"]=repr(error)
        raise
    finally:
        peer.shutdown()
        (args.output/"attachments-smoke-report.json").write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps({"checks":len(report["checks"]),"error":report["error"]}))
    return 0


if __name__=="__main__":
    raise SystemExit(main())
