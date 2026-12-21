#!/usr/bin/env python3
"""Live helper runtime, persistence and island UI checks on an owned loopback peer."""
import importlib.util,json,os,time,threading
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('native_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)
spec=importlib.util.spec_from_file_location('controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)

class Peer(BaseHTTPRequestHandler):
    requests=[]
    lock=threading.Lock()
    helper_calls=0
    spawns=0
    wakes=0
    release=threading.Event()
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        with Peer.lock:
            Peer.requests.append(body)
            tools={tool.get('function',{}).get('name') for tool in body.get('tools') or [] if isinstance(tool,dict)}
            parent='spawn_agent' in tools
            gate=False
            messages=body.get('messages') or []
            last=messages[-1] if messages else {}
            last_text=str(last.get('content') or '')
            last_assistant=max((i for i,m in enumerate(messages) if m.get('role')=='assistant'),default=-1)
            trailing_user=any(m.get('role')=='user' and 'news of your helpers' not in str(m.get('content') or '') for m in messages[last_assistant+1:])
            if parent and 'news of your helpers' in last_text and not trailing_user:
                Peer.wakes+=1
                message={'content':'Read the helper report.'};finish='stop'
                wait=0
            elif parent:
                if last.get('role')=='tool':
                    message={'content':'Helper is on it.'};finish='stop'
                else:
                    Peer.spawns+=1
                    title=['Inspect site','Inspect again','Inspect third'][min(Peer.spawns,3)-1]
                    args={'task_name':title,'message':'Read the workspace folder and report the result.'}
                    message={'content':'','tool_calls':[{'id':f'spawn-{Peer.spawns}','type':'function','function':{'name':'spawn_agent','arguments':json.dumps(args)}}]};finish='tool_calls'
                wait=0
            else:
                Peer.helper_calls+=1
                gate=Peer.helper_calls in (1,3)
                wait=0.0 if gate else 0.2
                message={'content':'Helper report: all good'};finish='stop'
        if gate:Peer.release.wait(120)
        if wait:time.sleep(wait)
        reply=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':2}}).encode()
        try:
            self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)
        except(BrokenPipeError,ConnectionResetError):pass

def main():
    output=Path(os.environ.get('SCORIA_HELPERS_OUTPUT',ROOT/'rust/visual/native/helpers-live-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_HELPERS_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'helpers-profile';store=profile/'store';(store/'providers').mkdir(parents=True);workspace=ui.temporary/'workspace';workspace.mkdir()
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            prefs=store/'native-preferences.json';prefs.write_text(json.dumps({'provider':'custom','model':'helpers-fixture','workspace':str(workspace),'mode':'ask'}))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned Helpers peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'helpers-fixture'}))
            f=state.Flow(ui,report,'helpers-live').start('empty',profile)
            try:
                def helper_record():
                    index=state.read(store/'index.json') or {}
                    chats=index.get('chats') or []
                    if not chats:return None,None
                    path=store/'helpers'/(chats[0]['id']+'.json')
                    return path,state.read(path)
                def helper_items(raw):
                    if isinstance(raw,list):return raw
                    return (raw or {}).get('items') or []
                def helpers_file():
                    path,raw=helper_record()
                    return path,helper_items(raw)
                f.click(650,482);f.text('Hand this to a helper');f.keys('Return')
                state.wait(lambda:(helpers_file()[1] or [{}])[0].get('state')=='working','Helper did not start')
                f.check('Main spawn_agent call starts a real provider helper turn',Peer.helper_calls>=1)
                state.wait(lambda:(helpers_file()[1] or [{}])[0].get('state')=='working','Helper working state did not persist')
                path,raw=helper_record()
                f.check('Helper records use the Source version/items envelope',isinstance(raw,dict) and raw.get('version')==1 and isinstance(raw.get('items'),list) and raw['items'][0].get('state')=='working')
                f.shot('working-capsule')
                f.click(755,52)
                f.expect_text('Inspect site','Helper panel shows the helper title')
                f.expect_text('Hide helpers','Helper panel shows its close control');f.shot('working-panel')
                controls.click_word(f,'Stop',min_x=300)
                Peer.release.set()
                state.wait(lambda:(helpers_file()[1] or [{}])[0].get('state')=='stopped','Helper Stop did not stop the helper',timeout=15)
                f.check('Stop persists a stopped helper with its conversation',bool((helpers_file()[1][0].get('messages')or[])))
                f.shot('stopped')
                controls.click_word(f,'Hide',min_x=300)
                f.click(700,760);f.text('Hand this to another helper');f.keys('Return')
                state.wait(lambda:len(helpers_file()[1] or [])==2 and helpers_file()[1][1].get('title')=='Inspect again' and helpers_file()[1][1].get('state') in ('working','done'),'Second helper did not start')
                f.check('Second spawn_agent call adds a second helper',Peer.helper_calls>=2)
                state.wait(lambda:(helpers_file()[1] or [{},{}])[1].get('state')=='done','Second helper did not finish',timeout=15)
                path,saved=helpers_file()
                f.check('Helper records persist both helpers under helpers/<chat>.json',len(saved)==2 and saved[0]['title']=='Inspect site' and saved[1]['title']=='Inspect again')
                f.check('Finished helper stores the final report',saved[1].get('final')=='Helper report: all good' and len(saved[1].get('messages')or[])>0)
                f.shot('done-capsule')
                f.click(755,52)
                f.expect_text('Inspect again','Panel lists the finished helper')
                f.expect_text('Helper report','Panel shows the finished report summary');f.shot('done-panel')
                state.wait(lambda:(helpers_file()[1] or [{},{}])[1].get('reported') is True,'Helper report was not read by the main agent',timeout=15)
                state.wait(lambda:any('Read the helper report.' in json.dumps(state.read(item)) for item in (store/'chats').glob('*.json')),'Main agent did not wake for the helper report',timeout=15)
                f.check('Main agent wakes automatically and marks the report read',Peer.wakes>=1 and (helpers_file()[1] or [{},{}])[1].get('reported') is True)
                wake_requests=[req for req in Peer.requests if 'news of your helpers' in json.dumps(req)]
                f.check('Wake request carries the helper report note',any('Helper report: all good' in json.dumps(req) for req in wake_requests))
                f.shot('wake-complete')
                helper_requests=[req for req in Peer.requests if 'spawn_agent' not in {tool.get('function',{}).get('name') for tool in req.get('tools') or [] if isinstance(tool,dict)}]
                f.check('Helper turns never receive helper tools or helper prompt',len(helper_requests)==2 and all('spawn_agent' not in json.dumps(req) and '# Helpers' not in json.dumps(req) for req in helper_requests))

                # Background wake: switch to a blank new chat while a helper works in the saved chat.
                try:controls.click_word(f,'Hide',min_x=300)
                except AssertionError:pass
                Peer.release.clear()
                f.click(700,760);f.text('Hand this to a third helper');f.keys('Return')
                state.wait(lambda:any(h.get('state')=='working' and h.get('title')=='Inspect third' for h in helpers_file()[1] or []),'Third helper did not start',timeout=15)
                f.check('Third helper starts in the saved chat and waits on the owned peer',Peer.helper_calls>=3)
                state.wait(lambda:any('Helper is on it.' in json.dumps(state.read(item)) for item in (store/'chats').glob('*.json')),'Spawn turn did not finish',timeout=15)
                time.sleep(.3)
                wakes_before=Peer.wakes
                f.keys('ctrl+n')
                deadline=time.monotonic()+10
                while time.monotonic()<deadline:
                    if 'at work' not in f.ocr('background-new-chat').casefold():break
                    time.sleep(.25)
                else:raise AssertionError('New chat still showed the helper island')
                f.check('Switching to a new chat hides the helper island while its helper works',True)
                Peer.release.set()
                state.wait(lambda:any(h.get('title')=='Inspect third' and h.get('reported') is True for h in helpers_file()[1] or []),'Third helper report was not read while another chat was open',timeout=20)
                state.wait(lambda:any('Read the helper report.' in json.dumps(state.read(item)) for item in (store/'chats').glob('*.json')),'Saved chat did not receive the background wake reply',timeout=20)
                time.sleep(.4)
                f.check('Background chat wakes automatically in a hidden worker',Peer.wakes==wakes_before+1)
                index=state.read(store/'index.json') or {}
                chat_id=index['chats'][0]['id']
                chat=state.read(store/'chats'/(chat_id+'.json')) or {}
                messages=chat.get('messages') or []
                user_texts=[m.get('text') for m in messages if m.get('role')=='user']
                assistant_texts=[m.get('text') for m in messages if m.get('role')=='assistant']
                f.check('Background wake appends no visible user bubble and saves the reply','Hand this to a third helper' in user_texts and not any('Read the helper report.' in str(t) for t in user_texts) and assistant_texts[-1]=='Read the helper report.')
                visible=f.ocr('background-wake-done').casefold()
                f.check('Background wake leaves the open blank chat untouched', 'explain something clearly' in visible and 'at work' not in visible and 'all done' not in visible)
                f.shot('background-wake-complete')
                report['helper_file']=helper_items(helper_record()[1])
            finally:
                report['requests']=Peer.requests
                Peer.release.set()
                f.shot('final-observation')
                if f.process and f.process.poll()is None:
                    try:f.keys('ctrl+q')
                    except BaseException:pass
                f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['request_count']=len(Peer.requests);(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
