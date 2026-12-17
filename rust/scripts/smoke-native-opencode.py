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
    def log_message(self,*_):pass
    def reply(self,body,kind='application/json'):
        data=body.encode();self.send_response(200);self.send_header('Content-Type',kind);self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
    def do_GET(self):
        self.seen.append({'path':self.path,'headers':dict(self.headers),'body':None})
        if self.path=='/console/api/v1/models':self.reply('{}');return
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
                f.click(700,473);f.text('owned-physical-fixture')
                controls.click_word(f,'Check');state.wait(lambda:len(state.read(store/'native-models.json',[]))==4,'OpenCode models did not persist')
                models=state.read(store/'native-models.json')
                f.check('Physical connection verifies the key then loads the public paid chat catalogue',len(models)==4 and all(m['api']!='excluded-free' for m in models))
                f.check('Discovery preserves all four advertised routes plus group and pricing metadata',{m['route']['kind'] for m in models}=={'messages','responses','chat-completions','generate-content'} and all(m['group']=='DeepSeek' and m['price']['in']==0.000002 for m in models))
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
                f.shot('session-followup')
                f.check('API credentials never persist into profile JSON',all('owned-physical-fixture' not in p.read_text() for p in profile.rglob('*.json')))
                auth=[row for row in Peer.seen if row['path']=='/console/api/v1/models'];catalog=[row for row in Peer.seen if row['path']=='/inference/v1/models']
                f.check('Public catalogue reads omit authentication after the native key check',bool(auth) and bool(catalog) and all(not any(k.lower()=='authorization' for k in row['headers']) for row in catalog))
                report['requests']=[{'path':row['path'],'model':(row['body'] or {}).get('model')} for row in Peer.seen]
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
