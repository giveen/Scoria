#!/usr/bin/env python3
"""Drive native routine creation and real scheduled agent transport in an isolated profile."""
import importlib.util
import json
from pathlib import Path
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('controls', Path(__file__).with_name('smoke-native-controls.py'))
controls = importlib.util.module_from_spec(spec); spec.loader.exec_module(controls)
state = controls.state

class Peer(BaseHTTPRequestHandler):
    requests = []
    release = threading.Event()
    def log_message(self, *_): pass
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.requests.append(body)
        if len(self.requests) == 2: self.release.wait(20)
        text = body['messages'][-1]['content']
        reply = json.dumps({'choices':[{'message':{'content':'Completed: ' + text},'finish_reason':'stop'}]}).encode()
        self.send_response(200); self.send_header('Content-Type','application/json')
        self.send_header('Content-Length',str(len(reply))); self.end_headers()
        try: self.wfile.write(reply)
        except BrokenPipeError: pass

def main():
    output = ROOT/'rust/visual/native/routines-smoke'; output.mkdir(parents=True,exist_ok=True)
    report = {'checks': [], 'error': None}
    server = ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria', output, software=True) as ui:
            report['binary_sha256'] = ui.binary_sha256
            profile = ui.temporary/'routine-profile'; (profile/'store/providers').mkdir(parents=True)
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'routine-fixture','mode':'ask'}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Routine mock','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'routine-fixture'}))
            f = state.Flow(ui,report,'routines').start('empty',profile)
            try:
                f.click(650,482); f.text('Start routine chat'); f.keys('Return')
                state.wait(lambda:len(Peer.requests)==1,'Initial turn not sent')
                state.wait(lambda:any('Completed: Start routine chat' in path.read_text() for path in (profile/'store/chats').glob('*.json')),'Initial turn not saved')
                point = controls.word_point(f,'Routines',max_x=240)
                f.click(200,point[1])
                f.shot('editor')
                # Native input coordinates are fixed by the window geometry; controls use observed text.
                _,task_y=controls.word_point(f,'Task',min_x=240); f.click(450,task_y+48); f.text('Scheduled native task')
                controls.click_word(f,'Save')
                path = profile/'store/routines.json'
                state.wait(lambda:bool(state.read(path,{}).get('items')),'Routine creation did not persist')
                item = state.read(path)['items'][0]
                chat_path = profile/f"store/chats/{item['chat']}.json"
                f.check('Physical routine creation saves the original routine schema',item['text']=='Scheduled native task' and item['rule']=={'kind':'daily','time':'09:00'})
                f.expect_text('Scheduled','Routine set pill renders in its chat after manual creation')
                f.check('Manual routine creation keeps its set pill and transcript',any(m.get('role')=='routine' and m.get('kind')=='set' and m.get('text')=='Scheduled native task' for m in state.read(chat_path,{}).get('messages',[])))
                controls.click_word(f,'Scheduled',min_x=300)
                f.expect_text('Task','Routine pill opens the routine editor')
                controls.click_word(f,'Cancel',min_x=100)
                controls.click_word(f,'Pause')
                state.wait(lambda:state.read(path)['items'][0]['paused'],'Routine pause not saved')
                f.check('Pausing preserves its saved schedule',state.read(path)['items'][0]['rule']==item['rule'])
                controls.click_word(f,'Run')
                state.wait(lambda:len(Peer.requests)==2,'Manual routine never reached the real agent transport')
                f.check('Manual run uses the routine chat with its own task history',Peer.requests[1]['messages'][-1]['content']=='Scheduled native task' and not any(m.get('content')=='Start routine chat' for m in Peer.requests[1]['messages']))
                f.shot('running')
                Peer.release.set()
                state.wait(lambda:any(run['status']=='success' for run in state.read(path,{}).get('nativeRuns',[])),'Routine did not finish')
                f.check('Routine outcome is durable and contains no transcript',state.read(path)['nativeRuns'][-1]['result']=={'chat':item['chat']})
                f.check('Manual run keeps paused schedule unchanged',state.read(path)['items'][0]['paused'] and state.read(path)['items'][0]['next']==item['next'])
                f.expect_text('Success','Completed routine outcome appears in the native list')
                controls.click_word(f,'Remove')
                state.wait(lambda:not state.read(path)['items'],'Routine remove not saved')
                f.check('Removing a routine retains its conversation',chat_path.exists())
                state.wait(lambda:any(m.get('role')=='routine' and m.get('kind')=='removed' for m in state.read(chat_path,{}).get('messages',[])),'Manual routine pill was not saved into its chat')
                f.check('Manual routine removal pill is kept in the chat',any(m.get('role')=='routine' and m.get('kind')=='removed' and m.get('text')=='Scheduled native task' for m in state.read(chat_path)['messages']))
                f.shot('removed')
                controls.click_word(f,'Scheduled',max_x=240)
                f.click(650,752); f.text('Visible unsent draft')
                f.shot('draft-before-schedule')
                # Simulate an imported due routine, leaving all dispatch and model I/O to the app.
                scheduled = dict(item, id='automatic-fixture', text='Automatic native task', paused=False,
                                 next=int(time.time()*1000)+2500, rule={'kind':'once','at':int(time.time()*1000)+2500})
                saved = state.read(path); saved['items']=[scheduled]; path.write_text(json.dumps(saved))
                state.wait(lambda:len(Peer.requests)==3,'Due routine was not dispatched automatically')
                state.wait(lambda:any(run['routineId']=='automatic-fixture' and run['status']=='success' for run in state.read(path).get('nativeRuns',[])),'Due routine did not finish')
                f.check('Due routine runs without a manual click',Peer.requests[2]['messages'][-1]['content']=='Automatic native task')
                state.wait(lambda:any(m.get('role')=='user' and m.get('routine',{}).get('id')=='automatic-fixture' and m.get('at') for p in (profile/'store/chats').glob('*.json') for m in state.read(p,{}).get('messages',[])),'Scheduled routine entry did not keep routine run metadata')
                f.expect_text('Automatic native task','Scheduled routine entry renders as a running pill in its chat')
                state.wait(lambda:'Completed: Automatic native task' in f.ocr(),'Scheduled routine reply did not appear in its chat')
                f.shot('automatic-finished')
                point = controls.word_point(f,'Visible')
                f.click(*point)
                f.keys('Return')
                state.wait(lambda:len(Peer.requests)==4,'Scheduled run lost the visible composer draft or focus')
                f.check('Scheduled worker preserves visible draft and loads its saved reply',Peer.requests[3]['messages'][-1]['content']=='Visible unsent draft' and any(m.get('content')=='Completed: Automatic native task' for m in Peer.requests[3]['messages']))
                f.shot('draft-sent-after-routine')
            finally: Peer.release.set(); f.close()
    except BaseException as error: report['error']=repr(error); raise
    finally:
        Peer.release.set(); server.shutdown()
        (output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__ == '__main__': main()
