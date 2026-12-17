#!/usr/bin/env python3
"""OpenCode native catalogue/session routing against an owned local HTTP peer."""
import importlib.util,json,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('opencode_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
class Peer(BaseHTTPRequestHandler):
    seen=[]
    old_started=threading.Event()
    old_release=threading.Event()
    def log_message(self,*_):pass
    def reply(self,body,kind='application/json'):
        data=body.encode();self.send_response(200);self.send_header('Content-Type',kind);self.send_header('Content-Length',str(len(data)));self.end_headers()
        try:self.wfile.write(data)
        except (BrokenPipeError,ConnectionResetError):pass
    def do_GET(self):
        self.seen.append({'path':self.path,'headers':dict(self.headers),'body':None})
        if self.path=='/console/api/v1/models':
            if self.headers.get('Authorization') in ['Bearer pending-old-key','Bearer bad-current-key']:
                if self.headers.get('Authorization')=='Bearer pending-old-key':self.old_started.set();self.old_release.wait(10)
                data=b'{"error":{"message":"STALE_KEY_REJECTED"}}';self.send_response(401);self.send_header('Content-Length',str(len(data)));self.end_headers()
                try:self.wfile.write(data)
                except (BrokenPipeError,ConnectionResetError):pass
                return
            self.reply('{}');return
        base=f'http://127.0.0.1:{self.server.server_port}'
        rows=[]
        for model,kind in [('owned-chat','chat-completions'),('owned-gemini','generate-content'),('owned-messages','messages'),('owned-responses','responses')]:
            rows.append({'id':model,'name':model,'type':'chat','canonical_id':'deepseek/'+model,'limit':{'input':128000,'output':8192},'modalities':{'input':['text/plain','image/png']},'capabilities':{'tools':{'supported':True},'reasoning':{'supported':True,'effort':['low','high']}},'cost':{'text':{'input':{'price':2},'output':{'price':4}}},'api':{kind:{'base_url':base+'/advertised/v1','compatibility':{'reasoning_field':'thinking'}}}})
        rows.append({'id':'excluded-free','type':'chat'})
        self.reply(json.dumps({'data':rows}))
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.seen.append({'path':self.path,'headers':dict(self.headers),'body':body})
        reply='data: '+json.dumps({'choices':[{'delta':{'content':'OpenCode native route completed'},'finish_reason':'stop'}],'usage':{'prompt_tokens':7,'completion_tokens':4}})+'\n\ndata: [DONE]\n\n'
        self.reply(reply,'text/event-stream')
def main():
    output=ROOT/'rust/visual/native/opencode-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'profile';store=profile/'store';(store/'providers').mkdir(parents=True)
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            workspace=ui.temporary/'workspace';workspace.mkdir()
            (store/'native-preferences.json').write_text(json.dumps({'provider':'opencode','model':'opencode:owned-chat','workspace':str(workspace),'mode':'ask'}))
            (store/'providers/opencode.json').write_text(json.dumps({'id':'opencode','name':'OpenCode','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'owned-chat'}))
            f=state.Flow(ui,report,'opencode').start('provider-opencode',profile)
            try:
                f.shot('settings-disconnected')
                f.expect_text('Paid from your balance','OpenCode API card identifies pay-as-you-go billing')
                f.expect_text('billed by OpenCode','The source key hint identifies the billing provider')
                f.check('OpenCode uses the source compact key card',not any(text in f.ocr('source-card') for text in ['Server address','Model name','Check connection']))
                f.click(840,380);f.text('owned-physical-fixture')
                state.wait(lambda:len(state.read(store/'native-models.json',[]))==4,'OpenCode models did not persist')
                models=state.read(store/'native-models.json')
                f.check('Physical connection verifies the key then loads the public paid chat catalogue',len(models)==4 and all(m['api']!='excluded-free' for m in models))
                f.check('Discovery preserves all four advertised routes plus group and pricing metadata',{m['route']['kind'] for m in models}=={'messages','responses','chat-completions','generate-content'} and all(m['group']=='DeepSeek' and m['price']['in']==0.000002 for m in models))
                f.expect_text('4 models','The verified key changes the source connection badge to its model count')
                f.check('The API key begins concealed','owned-physical-fixture' not in f.ocr('key-concealed'))
                f.click(980,371);f.expect_text('owned-physical-fixture','The native eye reveals the key on demand');f.shot('key-revealed');f.keys('space');f.check('Keyboard activation conceals the key','owned-physical-fixture' not in f.ocr('key-concealed-again'))
                f.replace(840,371,'pending-old-key');state.wait(lambda:Peer.old_started.is_set(),'Debounced old-key probe did not start')
                f.replace(840,371,'owned-physical-fixture');state.wait(lambda:sum(row['path']=='/inference/v1/models' for row in Peer.seen)>=2,'New-key catalogue did not load')
                Peer.old_release.set();time.sleep(.4);f.check('An old key rejection cannot replace the newer verified account badge','STALE_KEY_REJECTED' not in f.ocr('latest-key-wins'));f.expect_text('4 models','The last key retains its accepted model count')
                f.replace(840,371,'bad-current-key');f.expect_text('accept the API key','A current rejected key uses the source localized authentication error');f.expect_text('Not connected','A rejected current key never retains the accepted badge');f.shot('current-key-rejected')
                before_models=(store/'native-models.json').read_bytes();before_calls=len(Peer.seen)
                f.click(840,371);f.keys('ctrl+a','BackSpace');f.expect_text('Not connected','Clearing the key removes the accepted connection badge');time.sleep(.5)
                f.check('Clearing the key retains catalogue metadata and sends no unauthenticated check',(store/'native-models.json').read_bytes()==before_models and len(Peer.seen)==before_calls)
                f.shot('key-cleared');f.click(840,371);f.text('owned-physical-fixture');state.wait(lambda:sum(row['path']=='/inference/v1/models' for row in Peer.seen)>=3,'Restored-key catalogue did not load');f.expect_text('4 models','A replacement key restores the verified model badge')
                f.shot('models-loaded');f.keys('Escape');f.click(650,500);f.text('Use this advertised OpenCode route');f.keys('Return')
                f.expect_text('OpenCode native route completed','A real native send completes over the advertised OpenCode protocol')
                posts=[row for row in Peer.seen if row['body'] is not None]
                f.check('Inference goes to the advertised route rather than the old Zen endpoint',len(posts)==1 and posts[0]['path']=='/advertised/v1/chat/completions')
                first_session=next((v for k,v in posts[0]['headers'].items() if k.lower()=='x-opencode-session'),'')
                f.check('Native inference sends an opaque session and named client',bool(first_session) and any(k.lower()=='user-agent' and v.startswith('OpenGhost/') for k,v in posts[0]['headers'].items()))
                f.shot('advertised-route-completed');f.click(650,750);f.text('Keep the same session');f.keys('Return')
                state.wait(lambda:len([r for r in Peer.seen if r['body'] is not None])==2,'Second native request missing')
                posts=[row for row in Peer.seen if row['body'] is not None]
                second_session=next(v for k,v in posts[1]['headers'].items() if k.lower()=='x-opencode-session')
                f.check('Successive native turns retain the same chat session',first_session==second_session)
                f.expect_text('OpenCode native route completed','A second reply completes without reselecting the model')
                state.wait(lambda:any(sum(m.get('role')=='assistant' for m in state.read(path).get('messages',[]))>=2 for path in (store/'chats').glob('*.json')),'Second reply did not persist')
                f.shot('session-followup')
                f.check('API credentials never persist into profile JSON',all('owned-physical-fixture' not in p.read_text() for p in profile.rglob('*.json')))
                auth=[row for row in Peer.seen if row['path']=='/console/api/v1/models'];catalog=[row for row in Peer.seen if row['path']=='/inference/v1/models']
                f.check('Public catalogue reads omit authentication after the native key check',bool(auth) and bool(catalog) and all(not any(k.lower()=='authorization' for k in row['headers']) for row in catalog))
                report['requests']=[{'path':row['path'],'model':(row['body'] or {}).get('model')} for row in Peer.seen]
                f.close();f.start('provider-opencode-go',profile);f.expect_text('Subscription','OpenCode Go card identifies subscription billing');f.expect_text('Paid models included','OpenCode Go displays its source subscription key hint');f.shot('go-settings-disconnected')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
