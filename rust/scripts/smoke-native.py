#!/usr/bin/env python3
"""Real GPUI window -> physical Enter -> model transport -> approved native write."""
import importlib.util
import json
from pathlib import Path
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('capture_native',Path(__file__).with_name('capture-native.py'))
capture=importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)

class Peer(BaseHTTPRequestHandler):
    requests=[]
    def log_message(self,*_): pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.requests.append(body)
        if any(message['role']=='tool' for message in body['messages']):
            message={'content':'Native turn finished'}
            finish='stop'
        else:
            message={'content':'','tool_calls':[{'id':'native-write','type':'function','function':{'name':'write_file','arguments':json.dumps({'path':'approved.txt','content':'approved native write'})}}]}
            finish='tool_calls'
        reply=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':5}}).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)

def wait(condition,label):
    deadline=time.monotonic()+15
    while time.monotonic()<deadline:
        if condition(): return
        time.sleep(.05)
    raise AssertionError(label)

def main():
    output=ROOT/'rust/visual/native/smoke'
    output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    peer=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=peer.serve_forever,daemon=True).start()
    try:
        with capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'profile';workspace=ui.temporary/'workspace';workspace.mkdir()
            (profile/'store/providers').mkdir(parents=True)
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'smoke-model','workspace':str(workspace),'mode':'ask'}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Local mock','base_url':f'http://127.0.0.1:{peer.server_port}','model':'smoke-model','kind':'openai'}))
            process,window,log,_=ui.open('basalt','empty',profile)
            try:
                capture.run(['xdotool','mousemove','--window',window,'650','500','click','1'],ui.env)
                capture.run(['xdotool','type','--clearmodifiers','Create the approved file'],ui.env)
                capture.run(['xdotool','key','Return'],ui.env)
                wait(lambda:len(Peer.requests)>0,'Physical Enter never reached model transport')
                time.sleep(.6)
                assert not (workspace/'approved.txt').exists(),'Write ran before approval'
                report['checks'].append('Model tool request waits for approval before writing')
                ui.shot(window,'basalt-native-approval')
                capture.run(['xdotool','mousemove','--window',window,'865','491','click','1'],ui.env)
                wait(lambda:(workspace/'approved.txt').exists(),'Physical approval did not run the tool')
                wait(lambda:len(Peer.requests)==2,'Tool result was not sent back to the model')
                wait(lambda:any('Native turn finished' in p.read_text() for p in (profile/'store/chats').glob('*.json')),'Final native answer was not saved')
                assert (workspace/'approved.txt').read_text()=='approved native write'
                report['checks'].extend(['Physical approval executes scoped write','Tool result reaches next model turn','Final answer persists in Electron-compatible chat store'])
                assert Peer.requests[1]['messages'][-1]['role']=='tool'
                assert all('text' not in message for message in Peer.requests[0]['messages'])
                report['checks'].append('UI-only metadata is removed from provider request history')
                ui.shot(window,'basalt-native-tool-completed')
            finally:
                ui.close(process,window,log)
    except BaseException as error:
        report['error']=repr(error)
        raise
    finally:
        peer.shutdown()
        (output/'smoke-report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
