#!/usr/bin/env python3
"""Ordinary native cards: real input, owned HTTP, private profile/keychain buses."""
import importlib.util,json,threading,time,sys
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from urllib.parse import urlparse
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('provider_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
class Peer(BaseHTTPRequestHandler):
    seen=[];inference=[];old_started=threading.Event();release=threading.Event();require_custom=False
    def log_message(self,*_):pass
    def do_GET(self):
        path=urlparse(self.path).path;provider=path.split('/')[1];key=self.headers.get('x-api-key') or self.headers.get('Authorization','').removeprefix('Bearer ')
        self.seen.append({'path':path,'key':key});status=200;body={}
        if key=='pending-old-key':self.old_started.set();self.release.wait(12)
        if provider in ['anthropic','deepseek','openrouter'] and key not in ['owned-card-key','restored-card-key']:
            status=401;body={'error':{'message':'STALE_OR_REJECTED_CARD_KEY'}}
        elif provider=='anthropic':
            if path.endswith('/models'):body={'data':[{'id':'claude-owned','display_name':'Owned Claude','max_input_tokens':200000,'max_tokens':8192,'capabilities':{'image_input':{'supported':True},'thinking':{'types':{}}}}],'has_more':False}
            else:status=404
        elif provider=='deepseek':body={'data':[{'id':'owned-deepseek','name':'Owned DeepSeek','context_window':128000,'max_output_tokens':8192,'input_modalities':['text','image'],'efforts':['low','high']}]}
        elif provider=='openrouter':
            if path.endswith('/models/user'):body={'data':[{'id':'owned/model','name':'Owned Company: Owned Router','context_length':128000,'architecture':{'input_modalities':['text','image'],'output_modalities':['text']},'supported_parameters':['tools','reasoning'],'reasoning':{'supported_efforts':['low','high']}}]}
            else:status=404
        elif provider=='local':
            if path=='/local/api/v1/models':body={'models':[{'key':'owned-local','type':'llm','max_context_length':262144,'loaded_instances':[{'id':'owned-local','config':{'context_length':65536}}],'capabilities':{'vision':True}}]}
            elif path=='/local/v1/models':body={'data':[{'id':'owned-local'}]}
            else:status=404
        elif provider=='custom':
            if self.require_custom and not key:status=401;body={'error':{'message':'owned key required'}}
            elif path=='/custom/models':status=404
            else:body={'data':[{'id':'owned-custom','context_window':262144,'architecture':{'input_modalities':['text','image']}}]}
        else:status=404
        data=json.dumps(body).encode();self.send_response(status);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(data)));self.end_headers()
        try:self.wfile.write(data)
        except (BrokenPipeError,ConnectionResetError):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.inference.append({'path':self.path,'body':body})
        if self.path=='/local/v1/chat/completions' and body.get('tools'):
            data=b'{"error":{"message":"tools are not supported"}}';self.send_response(400);kind='application/json'
        else:
            data=('data: '+json.dumps({'choices':[{'delta':{'content':'LOCAL_CARD_TRANSPORT_COMPLETED'},'finish_reason':'stop'}],'usage':{'prompt_tokens':4,'completion_tokens':6}})+'\n\ndata: [DONE]\n\n').encode();self.send_response(200);kind='text/event-stream'
        self.send_header('Content-Type',kind);self.send_header('Content-Length',str(len(data)));self.end_headers()
        try:self.wfile.write(data)
        except (BrokenPipeError,ConnectionResetError):pass
def profile(ui,id,port,suffix=''):
    path=ui.temporary/('card-'+id+suffix);store=path/'store';(store/'providers').mkdir(parents=True)
    for name in ['quick','awake','notify']:(path/(name+'.json')).write_text('{"on":false}')
    workspace=ui.temporary/('workspace-'+id);workspace.mkdir(exist_ok=True)
    (store/'native-preferences.json').write_text(json.dumps({'provider':'local' if id=='local' else 'custom','model':'local:owned-local' if id=='local' else 'custom:retained-choice','mode':'ask','workspace':str(workspace)}))
    (store/'providers'/f'{id}.json').write_text(json.dumps({'id':id,'name':id,'kind':'anthropic' if id=='anthropic' else 'openai','base_url':f'http://127.0.0.1:{port}/{id}'+('/v1' if id in ['anthropic','deepseek','openrouter','local'] else ''),'model':'','preserveProviderMetadata':{'keep':True}}))
    return path
def main():
    output=ROOT/'rust/visual/native/provider-cards-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start();report['owned_origin']=f'http://127.0.0.1:{server.server_port}'
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            for id in ['anthropic','deepseek','openrouter','local','custom']:
                Peer.require_custom=id=='custom';path=profile(ui,id,server.server_port);f=state.Flow(ui,report,'provider-'+id).start('provider-'+id,path)
                try:
                    f.shot('initial')
                    if id in ['local','custom']:f.scroll('down');f.shot('initial-bottom');f.scroll('up')
                    if '--probe' in sys.argv:continue
                    baseline=(path/'store/native-preferences.json').read_bytes()
                    if id in ['anthropic','deepseek','openrouter']:
                        f.check(id+' source card removes generic server/save/connection controls',all(text not in f.ocr('card-controls') for text in ['Server address','Check connection','Save provider']))
                        f.click(840,371);f.text('owned-card-key');state.wait(lambda:len(state.read(path/'store/native-models.json',[]))==1,id+' catalogue did not persist')
                        f.expect_text('1 models',id+' working key changes the badge to its model count');f.check(id+' key starts concealed','owned-card-key' not in f.ocr('masked'));f.shot('connected')
                        f.click(980,371);f.expect_text('owned-card-key',id+' native eye reveals the credential');f.keys('space');f.check(id+' keyboard eye conceals the credential','owned-card-key' not in f.ocr('masked-again'))
                        if id=='deepseek':
                            f.replace(840,371,'pending-old-key');state.wait(Peer.old_started.is_set,'Old card check did not start');f.replace(840,371,'restored-card-key');state.wait(lambda:sum(row['key']=='restored-card-key' for row in Peer.seen)>0,'Replacement card check did not start');Peer.release.set();time.sleep(.4);f.expect_text('1 models','Old rejected key cannot replace a newer accepted card');f.check('Stale rejection never becomes visible','STALE_OR_REJECTED_CARD_KEY' not in f.ocr('new-key-wins'))
                        f.replace(840,371,'rejected-card-key');f.expect_text('Invalid API key' if id=='deepseek' else 'accept the API key',id+' current rejection uses the source translated error');f.expect_text('Not connected',id+' a rejected current key cannot retain its accepted badge');f.shot('rejected-key')
                        f.click(840,371);f.keys('ctrl+a','BackSpace');f.expect_text('Not connected',id+' clear removes the accepted badge');count=len(Peer.seen);time.sleep(.5);f.check(id+' clearing key sends no unauthenticated probe',len(Peer.seen)==count)
                        if id=='anthropic':
                            f.click(840,371);f.text('owned-card-key');f.replace(840,526,'unlisted-claude,unlisted-claude');state.wait(lambda:len(state.read(path/'store/native-models.json',[]))==2,'Anthropic handwritten model did not load');f.expect_text('2 models','Anthropic handwritten IDs autosave and augment the accepted catalogue');f.check('Anthropic deduplicates manually supplied model IDs',sum(model.get('api')=='unlisted-claude' for model in state.read(path/'store/native-models.json'))==1)
                    else:
                        if id=='local':
                            f.expect_text('107,000','Small-window local models explain the picker minimum');f.shot('small-window')
                            _,y=controls.word_point(f,'size',last=True,min_x=400);f.replace(840,y+6,'131072');state.wait(lambda:any(model.get('provider')=='local' and model.get('context')==131072 for model in state.read(path/'store/native-models.json',[])),'Local context did not autosave into model capabilities');f.check('Local manual context keeps the server training limit',any(model.get('limit')==262144 and model.get('context')==131072 for model in state.read(path/'store/native-models.json',[])));f.shot('manual-window')
                            _,y=controls.word_point(f,'name',last=True,min_x=400);f.replace(840,y+6,'manual-owned,manual-owned,second-owned');state.wait(lambda:len(state.read(path/'store/native-models.json',[]))==3,'Local manual model names did not augment discovery');f.expect_text('3 models','Local manual names deduplicate and retain discovered models')
                            _,y=controls.word_point(f,'size',last=True,min_x=400);f.replace(840,y+6,'99999');f.keys('Tab');state.wait(lambda:all(model.get('context',0)<107000 for model in state.read(path/'store/native-models.json',[])),'Small explicit context was incorrectly offered');f.expect_text('107,000','An undersized context leaves a visible minimum-window explanation');f.check('Local handwritten settings preserve the typed context',state.read(path/'store/native-provider-hand.json')['local']['context']=='99999')
                        else:
                            f.expect_text('asks for an API key','Custom keyless401 uses its specific source hint');f.shot('keyless-required')
                            f.click(840,490);f.text('owned-card-key');state.wait(lambda:len(state.read(path/'store/native-models.json',[]))==1,'Custom optional key did not validate');f.expect_text('1 models','A required custom key restores the accepted badge');f.check('Custom discovery tries the bare base then remembers its versioned base',any(row['path']=='/custom/models' for row in Peer.seen) and any(row['path']=='/custom/v1/models' for row in Peer.seen))
                            _,y=controls.word_point(f,'size',last=True,min_x=400);f.replace(840,y+6,'524288');state.wait(lambda:any(model.get('provider')=='custom' and model.get('context')==262144 for model in state.read(path/'store/native-models.json',[])),'Custom handwritten window did not respect the advertised limit');f.check('Custom manual context is capped by the server training limit',all(model.get('context')==262144 for model in state.read(path/'store/native-models.json',[])));f.shot('capped-window')
                    f.check(id+' card autosave preserves the active requested model and provider',(path/'store/native-preferences.json').read_bytes()==baseline)
                    f.check(id+' key never persists into profile JSON',all('owned-card-key' not in file.read_text() and 'restored-card-key' not in file.read_text() for file in path.rglob('*.json')))
                    f.check(id+' provider metadata survives autosave',state.read(path/'store/providers'/f'{id}.json')['preserveProviderMetadata']=={'keep':True})
                    if id=='local':
                        _,y=controls.word_point(f,'size',last=True,min_x=400);f.replace(840,y+6,'131072');state.wait(lambda:any(model.get('api')=='owned-local' and model.get('context')==131072 for model in state.read(path/'store/native-models.json',[])),'Local context did not restore before native send');before=len(Peer.seen);f.keys('Escape');f.click(650,482);f.text('Verify the local capability refusal refresh');f.keys('Return');f.expect_text('LOCAL_CARD_TRANSPORT_COMPLETED','A native local turn completes after an owned tool-capability refusal');state.wait(lambda:any(model.get('api')=='owned-local' and model.get('tools') is False for model in state.read(path/'store/native-models.json',[])),'Successful stale request did not refresh the native catalogue');f.check('Successful capability retry refreshes catalogue metadata through the owned turn event',len(Peer.seen)>before and len(Peer.inference)==2 and bool(Peer.inference[0]['body'].get('tools')) and not Peer.inference[1]['body'].get('tools'));f.shot('capability-refreshed')
                    f.shot('final')
                finally:Peer.release.set();f.close()
            path=profile(ui,'anthropic',server.server_port,'-malformed');manual=path/'store/native-provider-hand.json';manual.write_text('[]');before=manual.read_bytes();config=path/'store/providers/anthropic.json';config_before=config.read_bytes();count=len(Peer.seen);f=state.Flow(ui,report,'provider-malformed-hand').start('provider-anthropic',path)
            try:
                f.click(840,526);f.text('blocked-manual-name');f.expect_text('file was preserved','A malformed handwritten-settings store reports its preservation');f.check('Malformed manual data is never overwritten and cannot start a catalogue request',manual.read_bytes()==before and config.read_bytes()==config_before and len(Peer.seen)==count);f.shot('preserved')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['requests']=Peer.seen;report['inference']=[{'path':request['path'],'model':request['body'].get('model'),'tools':len(request['body'].get('tools',[]))}for request in Peer.inference];(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
