#!/usr/bin/env python3
"""Live Rules persistence/approval/effect checks on an owned loopback peer."""
import importlib.util,json,os,threading
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('rules_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
class Peer(BaseHTTPRequestHandler):
    requests=[]
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));Peer.requests.append(body)
        messages=body['messages'];at=max(i for i,m in enumerate(messages)if m['role']=='user');denied='denied fixture'in json.dumps(messages[at]).lower()
        tools=[m for m in messages[at+1:]if m['role']=='tool']
        if tools:message={'content':'Owned denied turn complete'if denied else'Owned approved turn complete'};finish='stop'
        else:
            args={'command':'printf owned > '+('deny-effect.txt'if denied else'ask-effect.txt')}
            message={'content':'','tool_calls':[{'id':'owned-rule-call','type':'function','function':{'name':'run_bash','arguments':json.dumps(args)}}]};finish='tool_calls'
        reply=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':2}}).encode()
        try:self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)
        except(BrokenPipeError,ConnectionResetError):pass
def main():
    output=Path(os.environ.get('SCORIA_RULES_OUTPUT',ROOT/'rust/visual/native/rules-live-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_RULES_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'rules-profile';store=profile/'store';(store/'providers').mkdir(parents=True);workspace=ui.temporary/'workspace';workspace.mkdir()
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            prefs=store/'native-preferences.json';prefs.write_text(json.dumps({'provider':'custom','model':'rules-fixture','workspace':str(workspace),'mode':'ask'}))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned Rules peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'rules-fixture'}))
            rulesfile=profile/'home/Scoria/rules.json';rulesfile.parent.mkdir(parents=True)
            rulesfile.write_text(json.dumps({'version':1,'rules':[
                {'id':'session','name':'Owned session','event':'SessionStart','then':[{'type':'context','text':'Owned session context'}]},
                {'id':'prompt','name':'Owned prompt','event':'UserPromptSubmit','then':[{'type':'context','text':'Owned prompt context'}]},
                {'id':'deny','name':'Owned deny','event':'PreToolUse','if':[{'field':'command','op':'contains','value':'deny-effect.txt'}],'then':[{'type':'deny','reason':'Owned denied reason'}]},
                {'id':'ask','name':'Owned ask','event':'PreToolUse','if':[{'field':'command','op':'contains','value':'ask-effect.txt'}],'then':[{'type':'ask'}]},
            ]}))
            f=state.Flow(ui,report,'rules-live').start('empty',profile)
            try:
                f.click(650,482);f.text('Owned denied fixture');f.keys('Return')
                def saved(text):return any(text in json.dumps(state.read(path))for path in(store/'chats').glob('*.json'))
                state.wait(lambda:saved('Owned denied turn complete'),'Denied Rules turn did not complete')
                entry=state.read(store/'index.json')['chats'][0];cwd=Path(entry['folder'])/(entry.get('space')or'')
                f.check('A denied tool has no owned workspace effect',not(cwd/'deny-effect.txt').exists())
                f.check('Session and prompt notes survive canonical persistence',saved('Owned session context')and saved('Owned prompt context'))
                f.check('The model receives the combined app prompt notes','Owned session context'in json.dumps(Peer.requests[0])and'Owned prompt context'in json.dumps(Peer.requests[0]))
                f.expect_text('Owned denied turn complete','Denied tool resumes with a visible assistant result');f.shot('denied-complete')
                controls.click_word(f,'ASK',last=True,min_x=400);state.wait(lambda:state.read(prefs).get('mode')=='auto','Mode did not become Auto')
                controls.click_word(f,'AUTO',last=True,min_x=400);state.wait(lambda:state.read(prefs).get('mode')=='full','Mode did not become Full')
                controls.click_word(f,'anything',min_x=400);f.text('Owned approval fixture');f.keys('Return');f.expect_text('Owned ask','Forced approval identifies its Rules owner in Full mode')
                f.check('Forced approval offers no persistent Always Allow','Always allow'not in f.ocr('forced-ask'))
                f.check('Forced approval waits before any tool effect',not(cwd/'ask-effect.txt').exists());f.shot('forced-ask')
                f.check('Full mode cannot bypass rule-forced approval',state.read(prefs).get('mode')=='full'and not(cwd/'ask-effect.txt').exists());f.shot('forced-ask-full')
                controls.click_word(f,'Allow',last=True,min_x=400);state.wait(lambda:saved('Owned approved turn complete'),'Approved Rules turn did not complete')
                f.check('Only the approved owned effect runs',(cwd/'ask-effect.txt').read_text()=='owned'and not(cwd/'deny-effect.txt').exists());f.shot('approved-complete')
            finally:
                report['requests']=Peer.requests
                report['saved_chats']=[state.read(path)for path in(store/'chats').glob('*.json')]
                f.shot('final-observation')
                if f.process and f.process.poll()is None:
                    try:f.keys('ctrl+q')
                    except BaseException:pass
                f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['request_count']=len(Peer.requests);(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
