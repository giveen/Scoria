#!/usr/bin/env python3
"""Physical shell/Git approval, decline, cancellation and Quit on an isolated desktop."""
import contextlib
import importlib.util
import json
import os
import shutil
import tempfile
import threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('command_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
class Peer(BaseHTTPRequestHandler):
    requests=[]
    def log_message(self,*args):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));Peer.requests.append(body)
        messages=body['messages'];at=max(i for i,m in enumerate(messages) if m['role']=='user');text=json.dumps(messages[at]).lower()
        if any(m['role']=='tool' for m in messages[at+1:]):message={'content':'Owned command reply completed'};finish='stop'
        else:
            name='run_bash';args={'command':"printf 'Native shell fixture' > approved.txt",'description':'Write the owned shell fixture'}
            if 'deny' in text:args={'command':'printf forbidden > denied.txt','description':'Deny this owned fixture write','approved':True,'readOnly':True}
            elif 'git' in text:name='git';args={'args':['version'],'description':'Read the installed Git version','readOnly':True}
            elif 'wait' in text:args={'command':f"sleep 30 & printf %s $! > {'quit' if 'quit' in text else 'cancel'}.pid; wait",'description':'Wait on an owned child process'}
            message={'content':'','tool_calls':[{'id':'command-fixture','type':'function','function':{'name':name,'arguments':json.dumps(args)}}]};finish='tool_calls'
        reply=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':3}}).encode()
        try:self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)
        except (BrokenPipeError,ConnectionResetError):pass
def running(pid):
    file=Path(f'/proc/{pid}/stat')
    try:return file.read_text().rsplit(') ',1)[1][0]!='Z'
    except FileNotFoundError:return False
def allow_once(flow):
    # The original card has both "Always allow" and "Allow". Select the
    # right-hand one-shot action rather than granting a persistent exception.
    point=controls.word_point(flow,'Always',min_x=400)
    controls.click_word(flow,'Allow',min_x=point[0]+70)
def main():
    output=ROOT/'rust/visual/native/commands-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix='scoria-command-evidence-') as pinned,contextlib.ExitStack() as cleanup:
            binary=Path(pinned)/'scoria';shutil.copy2(Path(os.environ.get('SCORIA_COMMAND_BINARY',ROOT/'rust/app/target/debug/scoria')),binary)
            with state.capture.NativeCapture(binary,output,software=True) as ui:
                report['binary_sha256']=ui.binary_sha256
                profile=ui.temporary/'command-profile';store=profile/'store';(store/'providers').mkdir(parents=True);workspace=ui.temporary/'workspace';workspace.mkdir()
                for name,value in [('awake',{'on':False,'lid':False}),('quick',{'on':False}),('notify',{'on':False})]:(profile/(name+'.json')).write_text(json.dumps(value))
                ui.env.update({'GIT_CONFIG_GLOBAL':str(ui.temporary/'no-global-git'),'GIT_CONFIG_SYSTEM':str(ui.temporary/'no-system-git'),'GIT_CONFIG_NOSYSTEM':'1'})
                (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'command-fixture','workspace':str(workspace),'mode':'ask'}))
                (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned command peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'command-fixture'}))
                f=state.Flow(ui,report,'commands').start('empty',profile)
                try:
                    f.click(650,500);f.text('Write an owned shell fixture');f.keys('Return');f.expect_text('Always allow','A native shell request opens the Ask approval card')
                    index=state.read(store/'index.json')['chats'][0];cwd=Path(index['folder'])/(index.get('space') or '');report['cwd_is_owned']=cwd.is_relative_to(workspace)
                    f.check('Shell effects wait for native approval',not (cwd/'approved.txt').exists() and report['cwd_is_owned']);f.shot('shell-awaiting-approval')
                    allow_once(f);state.wait(lambda:(cwd/'approved.txt').exists(),'Approved shell did not run');f.check('Approved shell executes inside the actual chat project',(cwd/'approved.txt').read_text()=='Native shell fixture')
                    f.expect_text('Owned command reply completed','The native tool result resumes its provider turn');f.shot('shell-complete')
                    def send(text,approval=True):
                        controls.click_word(f,'anything',min_x=400);f.text(text);f.keys('Return')
                        if approval:f.expect_text('Always allow','Ask approval is required again: '+text)
                    send('Deny the owned fixture write');controls.click_word(f,'Deny',last=True,min_x=400)
                    chat=store/'chats'/f"{index['id']}.json";state.wait(lambda:any(m.get('role')=='tool' and 'declined' in m.get('content','').lower() for m in state.read(chat)['messages']),'Denial was not persisted');f.check('A model-supplied approved/readOnly field cannot bypass Ask',not (cwd/'denied.txt').exists());f.shot('shell-declined')
                    send('Read the Git version',approval=False)
                    state.wait(lambda:any(m.get('role')=='tool' and 'git version' in m.get('content','') for m in state.read(chat)['messages']),'Git stdout did not reach the real saved tool result');f.check('Source read-only Git runs quietly in Ask and returns stdout',True);f.shot('git-complete')
                    send('Wait on an owned child for cancellation');allow_once(f);state.wait(lambda:(cwd/'cancel.pid').exists(),'Cancellation fixture did not start');pid=int((cwd/'cancel.pid').read_text());f.check('The approved shell owns a real running descendant',running(pid));f.shot('running-before-cancel')
                    f.scroll('down',20);f.click(1058,787);state.wait(lambda:not running(pid),'Native Stop did not kill its owned child');f.check('The real composer Stop cancels the command tree',True)
                    f.expect_text('Request cancelled','Cancellation finishes before a new native command turn')
                    send('Quit while an owned child waits');allow_once(f);state.wait(lambda:(cwd/'quit.pid').exists(),'Quit fixture did not start');pid=int((cwd/'quit.pid').read_text());f.shot('running-before-quit');f.keys('ctrl+q')
                    state.wait(lambda:f.process.poll() is not None,'App Quit did not finish');state.wait(lambda:not running(pid),'App Quit left its active owned command tree running');f.check('The actual application Quit hook cleans its active command tree',True)
                    f.check('The platform shell and Git schemas reach the real provider request',all(any(t['function']['name']==name for t in Peer.requests[0]['tools']) for name in ['run_bash','git']))
                finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
