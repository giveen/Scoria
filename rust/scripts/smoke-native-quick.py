#!/usr/bin/env python3
"""Native quick chat on a private X11 display and loopback model; no host shortcut/desktop changes."""
import argparse
import contextlib
import importlib.util
import json
from pathlib import Path
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('quick_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)
spec=importlib.util.spec_from_file_location('quick_attachments',Path(__file__).with_name('smoke-native-attachments.py'))
attachments=importlib.util.module_from_spec(spec);spec.loader.exec_module(attachments)

class Peer(BaseHTTPRequestHandler):
    requests=[]
    gate=threading.Event()
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));Peer.requests.append(body)
        text=json.dumps(body.get('messages',[]))
        if 'slow quick task' in text:Peer.gate.wait(40)
        answer='Slow quick task completed' if 'slow quick task' in text else 'Quick reply completed'
        reply=json.dumps({'choices':[{'message':{'content':answer},'finish_reason':'stop'}],'usage':{'total_tokens':3}}).encode()
        try:
            self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)
        except (BrokenPipeError,ConnectionResetError):pass # A busy Delete owns and cancels this request.

def main():
    parser=argparse.ArgumentParser();parser.add_argument('--probe',action='store_true');parser.add_argument('--settings-probe',action='store_true');parser.add_argument('--delete-probe',action='store_true');parser.add_argument('--geometry-probe',action='store_true');args=parser.parse_args()
    output=ROOT/('rust/visual/native/quick-geometry-smoke' if args.geometry_probe else 'rust/visual/native/quick-delete-smoke' if args.delete_probe else 'rust/visual/native/quick-smoke');output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'probe':args.probe};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);children=[]
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui, contextlib.ExitStack() as cleanup:
            report['binary_sha256']=ui.binary_sha256
            def stop_children():
                for child in reversed(children):
                    if child.poll() is None:child.terminate()
                    try:child.wait(timeout=3)
                    except subprocess.TimeoutExpired:child.kill();child.wait()
            cleanup.callback(stop_children)
            bus=subprocess.Popen(['dbus-daemon','--session','--nofork','--print-address=1'],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=ui.env);children.append(bus)
            address=bus.stdout.readline().strip();ui.env['DBUS_SESSION_BUS_ADDRESS']=address
            notices=ui.temporary/'quick-notifications.json'
            notifier=subprocess.Popen([str(ROOT/'rust/app/target/debug/examples/notification-fixture'),address,str(notices),str(ui.temporary/'notification-actions.json')],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,env=ui.env);children.append(notifier)
            state.wait(notices.exists,'Private quick notification fixture did not start')
            profile=ui.temporary/'quick-profile';store=profile/'store';(store/'providers').mkdir(parents=True)
            (profile/'awake.json').write_text(json.dumps({'on':False,'lid':False}))
            (profile/'notify.json').write_text(json.dumps({'on':True,'sound':False}))
            (profile/'quick.json').write_text(json.dumps({'on':True,'shortcut':'Ctrl+Alt+Q','width':380,'height':540,'fx':.5,'fy':.46}))
            (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'quick-fixture','mode':'ask'}))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned quick peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'quick-fixture'}))
            f=state.Flow(ui,report,'quick').start('empty',profile);main_window=f.window
            def find_quick():
                result=state.capture.run(['xdotool','search','--all','--onlyvisible','--pid',str(f.process.pid),'--name','^Scoria Quick Chat$'],ui.env,check=False)
                return result.stdout.strip().splitlines()[-1] if result.returncode==0 and result.stdout.strip() else None
            def focus_quick():
                state.wait(lambda:bool(find_quick()),'Global shortcut did not show a native quick window')
                f.window=find_quick();ui.expected_size=(380,540)
                state.capture.run(['xdotool','windowmove',f.window,'0','0'],ui.env)
                state.capture.run(['xdotool','windowfocus','--sync',f.window],ui.env);time.sleep(.5)
            try:
                time.sleep(.7);f.keys('ctrl+alt+q');focus_quick();f.shot('empty')
                f.check('An owned global shortcut opens the native quick window',True)
                if args.probe:return
                if args.geometry_probe:
                    def bounds():
                        reply=state.capture.run(['xdotool','getwindowgeometry','--shell',f.window],ui.env).stdout
                        return {k:int(v) for k,v in (line.split('=') for line in reply.splitlines()) if k in ['X','Y','WIDTH','HEIGHT']}
                    def drag(x,y,dx,dy):
                        b=bounds();state.capture.run(['xdotool','mousemove','--window',f.window,str(x),str(y),'mousedown','1'],ui.env);time.sleep(.15)
                        state.capture.run(['xdotool','mousemove','--sync',str(b['X']+x+dx),str(b['Y']+y+dy)],ui.env);time.sleep(.2)
                        state.capture.run(['xdotool','mouseup','1'],ui.env);time.sleep(.35)
                    def double(x,y):
                        state.capture.run(['xdotool','mousemove','--window',f.window,str(x),str(y),'click','--repeat','2','--delay','100','1'],ui.env);time.sleep(.5)
                    drag(190,20,120,90)
                    moved=bounds();f.check('Dragging the Quick title moves the actual popup by the pointer delta',moved['X']==120 and moved['Y']==90)
                    saved=state.read(profile/'quick.json')
                    f.check('Drag release persists the source normalized window center',abs(saved['fx']-(120+190)/1600)<1e-9 and abs(saved['fy']-(90+270)/1000)<1e-9)
                    drag(370,530,100,80)
                    resized=bounds();ui.expected_size=(resized['WIDTH'],resized['HEIGHT']);f.shot('resized')
                    f.check('The physical corner grip resizes the real Quick window',resized['WIDTH']==480 and resized['HEIGHT']==620)
                    saved=state.read(profile/'quick.json');f.check('Resize release persists logical card dimensions',saved['width']==480 and saved['height']==620)
                    double(470,610)
                    reset=bounds();ui.expected_size=(reset['WIDTH'],reset['HEIGHT']);f.shot('size-reset')
                    f.check('Double pressing the corner restores source dimensions about the existing center',reset['WIDTH']==380 and reset['HEIGHT']==540 and reset['X']==170 and reset['Y']==130)
                    double(190,20)
                    home=bounds();f.check('Double pressing the title restores the original screen shares',home['X']==610 and home['Y']==190)
                    drag(370,530,-500,-500)
                    minimum=bounds();f.check('Corner resize enforces the original340by380minimum',minimum['WIDTH']==340 and minimum['HEIGHT']==380)
                    state.capture.run(['xprop','-root','-f','_NET_WORKAREA','32c','-set','_NET_WORKAREA','0, 0, 1200, 800'],ui.env)
                    double(170,20)
                    work=bounds();f.check('Title reset honors the private desktop work area',work['X']==430 and work['Y']==178)
                    report['saved_quick']=state.read(profile/'quick.json');report['actual_bounds']=work
                    ui.expected_size=(work['WIDTH'],work['HEIGHT']);f.shot('workarea-home')
                    f.keys('Escape');state.wait(lambda:not find_quick(),'Geometry fixture could not hide Quick')
                    f.window=main_window;f.keys('ctrl+alt+q');state.wait(lambda:bool(find_quick()),'Geometry fixture could not reopen Quick')
                    f.window=find_quick();time.sleep(.3)
                    f.check('Reopening Quick restores the saved size and shares in the current work area',bounds()==work)
                    f.close();ui.expected_size=(1280,840);f=state.Flow(ui,report,'quick-restart').start('empty',profile)
                    time.sleep(.7);f.keys('ctrl+alt+q');state.wait(lambda:bool(find_quick()),'Restart did not restore Quick')
                    f.window=find_quick();time.sleep(.3)
                    f.check('Quick geometry survives process restart',bounds()==work)
                    ui.expected_size=(work['WIDTH'],work['HEIGHT']);f.shot('geometry-restarted');return
                f.text('quick task');f.keys('Return')
                f.expect_text('Quick reply completed','Quick chat completes a real loopback provider turn')
                chats=lambda:list((store/'chats').glob('*.json'))
                state.wait(lambda:bool(chats()),'Quick chat was not persisted')
                index=state.read(store/'index.json');chat=index['chats'][0]
                f.check('Quick chat is persisted in the original list with its quick marker',chat.get('quick') is True)
                f.check('A focused visible quick reply stays quiet across the main notification watcher',not state.read(notices)['notes'])
                f.shot('completed')
                if args.delete_probe:
                    kinds=['chats','mini','notes','record','drafts','permissions','helpers']
                    original=chat['id']
                    for kind in kinds:
                        target=store/kind/(original+'.json');target.parent.mkdir(exist_ok=True)
                        if kind!='chats':target.write_text(json.dumps({'ownedDeleteFixture':kind}))
                    picture_root=profile/'pictures';pictures=picture_root/original
                    (pictures/'nested').mkdir(parents=True);(pictures/'nested/opaque.webp').write_bytes(b'OGPS1 owned encrypted picture fixture')
                    (picture_root/'keep-other-chat').mkdir();(picture_root/'keep-other-chat/keep.webp').write_bytes(b'other chat picture fixture')
                    outside=ui.temporary/'picture-link-target';outside.mkdir();(outside/'keep').write_text('outside picture tree')
                    (pictures/'outside-link').symlink_to(outside,target_is_directory=True)
                    f.click(56,20);time.sleep(.3);f.shot('delete-armed')
                    f.check('The first Delete press preserves the chat and every source sidecar',all((store/kind/(original+'.json')).exists() for kind in kinds))
                    time.sleep(3.2);f.click(56,20);time.sleep(.3)
                    f.check('Delete confirmation expires after the original three-second window',(store/'chats'/(original+'.json')).exists())
                    f.click(56,20)
                    state.wait(lambda:not (store/'chats'/(original+'.json')).exists(),'Confirmed Quick delete did not remove its conversation')
                    f.check('Confirmed Delete removes all seven source stores and the latest index entry',all(not (store/kind/(original+'.json')).exists() for kind in kinds) and not any(c['id']==original for c in state.read(store/'index.json')['chats']))
                    state.wait(lambda:not any(p.name.startswith('.scoria-deleted-') for p in picture_root.iterdir()),'Deleted picture quarantine was not cleaned')
                    f.check('Permanent Delete removes only its picture tree and preserves other chats and symlink targets',not pictures.exists() and (picture_root/'keep-other-chat/keep.webp').exists() and (outside/'keep').read_text()=='outside picture tree')
                    time.sleep(.5);f.shot('deleted-empty')
                    f.text('slow quick task');f.keys('Return')
                    state.wait(lambda:any('slow quick task' in json.dumps(body) for body in Peer.requests),'Busy deletion fixture did not start')
                    state.wait(lambda:bool(chats()),'Busy quick chat did not save before deletion')
                    busy=chats()[0].stem;f.shot('delete-busy');f.click(56,20);f.click(56,20)
                    state.wait(lambda:not (store/'chats'/(busy+'.json')).exists(),'Deleting a busy Quick did not cancel and release its owner')
                    f.check('Deleting a busy quick chat cancels its real provider turn and removes its owner',not state.read(store/'index.json')['chats'])
                    Peer.gate.set();time.sleep(1)
                    f.check('A late provider response cannot resurrect a permanently deleted quick chat',not chats() and not state.read(store/'index.json')['chats'])
                    f.shot('busy-deleted-empty');return
                f.click(326,20);f.window=main_window;ui.expected_size=(1280,840)
                f.expect_text('Quick reply completed','Expanding an idle quick chat transfers its saved transcript to main')
                f.check('Idle expansion keeps exactly one stored conversation',len(chats())==1)
                f.shot('expanded-to-main')
                f.keys('ctrl+alt+q');focus_quick()
                dropper=attachments.Smoke(ui,report);dropper.window=f.window;cleanup.callback(dropper.cleanup)
                file=ui.temporary/'quick-attachment.txt';file.write_text('QUICK_ATTACHMENT_SENTINEL')
                dropper.start_drag_source();dropper.drop([file],x=190,y=325)
                f.expect_text('quick-attachment.txt','Quick composer accepts a physical file drop')
                f.text('slow quick task');f.keys('Return')
                state.wait(lambda:any('slow quick task' in json.dumps(body) for body in Peer.requests),'Slow quick turn did not start')
                f.check('Quick attachment text reaches the real provider request',any('QUICK_ATTACHMENT_SENTINEL' in json.dumps(body) for body in Peer.requests))
                f.shot('busy-before-renew')
                f.click(22,20);f.shot('renew-empty');f.text('second quick task');f.keys('Return')
                f.expect_text('Quick reply completed','Renew starts a second quick chat while retaining the first turn')
                Peer.gate.set()
                state.wait(lambda:any('Slow quick task completed' in file.read_text() for file in chats()),'Renew cancelled or lost the retired quick turn')
                f.check('The previous quick turn completes and persists after Renew',len(chats())==3)
                state.wait(lambda:any(note['body']=='Slow quick task completed' for note in state.read(notices)['notes']),'Retired quick reply was incorrectly treated as looking at the selected chat')
                f.check('A retired quick reply notifies while the selected quick chat stays focused',True)
                report['notifications']=state.read(notices)
                f.shot('before-hide')
                f.keys('Escape')
                state.wait(lambda:not find_quick(),'Escape did not hide quick chat')
                f.check('Hiding the quick window preserves the application and saved chats',f.process.poll() is None)
                f.window=main_window;ui.expected_size=(1280,840)
                if args.settings_probe:
                    state.capture.run(['xdotool','windowfocus','--sync',f.window],ui.env)
                    f.click(70,808)
                    state.capture.run(['xdotool','mousemove','--window',f.window,'950','650','click','--repeat','12','--delay','30','5'],ui.env);time.sleep(.5)
                    f.shot('settings-quick')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:Peer.gate.set();server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
