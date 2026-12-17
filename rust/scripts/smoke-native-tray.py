#!/usr/bin/env python3
"""Physical X11 close-to-tray ownership checks against a private SNI desktop and loopback model."""
import importlib.util
import contextlib
import json
from pathlib import Path
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('tray_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)

class Peer(BaseHTTPRequestHandler):
    gate=threading.Event()
    started=threading.Event()
    def log_message(self,*_):pass
    def do_POST(self):
        self.rfile.read(int(self.headers['Content-Length']));self.started.set()
        self.gate.wait(40)
        reply=json.dumps({'choices':[{'message':{'content':'The hidden turn completed without losing its owner'},'finish_reason':'stop'}],'usage':{'total_tokens':3}}).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)

def stop_children(children):
    for child in reversed(children):
        if child.poll() is None:child.terminate()
        try:child.wait(timeout=3)
        except subprocess.TimeoutExpired:child.kill();child.wait()
    children.clear()

def main():
    output=ROOT/'rust/visual/native/tray-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};children=[];server=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui, contextlib.ExitStack() as cleanup:
            cleanup.callback(stop_children,children)
            report['binary_sha256']=ui.binary_sha256
            bus=subprocess.Popen(['dbus-daemon','--session','--nofork','--print-address=1'],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=ui.env);children.append(bus)
            address=bus.stdout.readline().strip();ui.env['DBUS_SESSION_BUS_ADDRESS']=address
            events=ui.temporary/'tray-events.json';control=ui.temporary/'tray-control.json'
            fixture=subprocess.Popen([str(ROOT/'rust/app/target/debug/examples/tray-fixture'),address,str(events),str(control)],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,env=ui.env);children.append(fixture)
            state.wait(events.exists,'Private tray fixture did not start')
            notifications=ui.temporary/'notification-events.json'
            notifier=subprocess.Popen([str(ROOT/'rust/app/target/debug/examples/notification-fixture'),address,str(notifications),str(ui.temporary/'notification-control.json')],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,env=ui.env);children.append(notifier)
            state.wait(notifications.exists,'Private desktop notifications did not start')
            profile=ui.temporary/'tray-profile';store=profile/'store';(store/'providers').mkdir(parents=True)
            (profile/'awake.json').write_text(json.dumps({'on':False,'lid':False}))
            (profile/'quick.json').write_text(json.dumps({'on':False,'shortcut':'Ctrl+Alt+Q'}))
            (profile/'notify.json').write_text(json.dumps({'on':True,'sound':False}))
            at=int(time.time()*1000)+86400000
            (store/'routines.json').write_text(json.dumps({'version':1,'items':[{'id':'tray-live','chat':'future-chat','text':'Tomorrow fixture','next':at,'paused':False,'rule':{'kind':'once','at':at}}]}))
            (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'tray-fixture','mode':'ask'}))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned tray peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'tray-fixture'}))
            sequence=0
            def command(**values):
                nonlocal sequence
                sequence+=1;control.write_text(json.dumps({'sequence':sequence,**values}))
                state.wait(lambda:any(action['sequence']==sequence for action in state.read(events,{}).get('actions',[])),'Private tray action did not settle')
            def mapped():
                result=subprocess.run(['xwininfo','-id',f.window],env=ui.env,text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
                return result.returncode==0 and 'Map State: IsViewable' in result.stdout
            def rendered():
                try:f.shot('restored-ready');return True
                except RuntimeError as error:
                    if 'Native window is blank' not in str(error):raise
                    return False
            f=state.Flow(ui,report,'tray').start('empty',profile)
            try:
                state.wait(lambda:bool(state.read(events,{}).get('current')),'Native routine tray was not registered')
                f.check('A live routine registers a native tray with a real desktop host',True)
                quick=next(item for item in state.read(events)['menu'] if item['id']==2)
                f.check('Quick chat is not advertised before its real window is integrated',quick['visible'] is False)
                f.click(650,500);f.text('Complete this request while the main window is hidden');f.keys('Return')
                state.wait(Peer.started.is_set,'The owned model request did not start')
                state.capture.run([str(ROOT/'rust/app/target/debug/examples/x11-close-request'),f.window],ui.env)
                state.wait(lambda:not mapped(),'Closing a live-routine window did not hide it')
                f.check('Native Close hides the same X11 window and keeps its process alive',f.process.poll() is None)
                Peer.gate.set()
                state.wait(lambda:any('The hidden turn completed without losing its owner' in file.read_text() for file in (store/'chats').glob('*.json')),'Hidden main-window turn lost its owner')
                f.check('A model turn completes and saves while its owning window is hidden',f.process.poll() is None and not mapped())
                state.wait(lambda:bool(state.read(notifications,{}).get('notes')),'Hidden chat reply was incorrectly treated as visible')
                state.wait(lambda:any(event.get('count')==1 for event in state.read(notifications)['badges']),'Hidden reply did not increment its unread badge')
                f.check('An X11-unmapped chat is unseen and delivers a background notification with unread badge',True)
                report['hidden_reply_notifications']=state.read(notifications)
                command(action='open');state.wait(mapped,'Tray Open did not map the existing window')
                state.wait(rendered,'Mapped tray window did not render its restored frame')
                f.expect_text('The hidden turn completed','Tray Open restores the completed original conversation')
                f.shot('restored-completed-turn')
                state.capture.run([str(ROOT/'rust/app/target/debug/examples/x11-close-request'),f.window],ui.env);state.wait(lambda:not mapped(),'Second close did not hide the same window')
                command(host=False);state.wait(mapped,'Losing the tray host stranded the hidden window')
                f.check('Loss of the desktop tray host reveals the live root window',f.process.poll() is None)
                command(host=True);time.sleep(2.2)
                state.capture.run([str(ROOT/'rust/app/target/debug/examples/x11-close-request'),f.window],ui.env);state.wait(lambda:not mapped(),'Reattached host did not restore close-to-tray')
                command(action='quit');state.wait(lambda:f.process.poll() is not None,'Tray Quit did not terminate the native process')
                f.check('Tray Quit exits even when the main window is hidden',True)
                report['desktop']=state.read(events)
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:
        Peer.gate.set();server.shutdown()
        stop_children(children)
        (output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
