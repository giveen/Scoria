#!/usr/bin/env python3
"""Physical grouped-model navigation and transactional switching over owned HTTP."""
import importlib.util,json,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('picker_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
class Peer(BaseHTTPRequestHandler):
    requests=[];fail=False;hold=False;release=threading.Event()
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
        if self.hold:self.release.wait(15)
        if self.fail:
            data=b'{"error":{"message":"OWNED_SUMMARY_FAILURE"}}';self.send_response(400)
        else:
            text='The user is working on the model picker. Preserve the original project folder, all requested details, and the outstanding implementation task. This owned summary permits the next model to continue safely.'
            data=('data: '+json.dumps({'choices':[{'delta':{'content':text},'finish_reason':'stop'}],'usage':{'prompt_tokens':4,'completion_tokens':30}})+'\n\ndata: [DONE]\n\n').encode();self.send_response(200);self.send_header('Content-Type','text/event-stream')
        self.send_header('Content-Length',str(len(data)));self.end_headers()
        try:self.wfile.write(data)
        except (BrokenPipeError,ConnectionResetError):pass
def profile(ui,name,port,models,chosen,history=False):
    path=ui.temporary/name;store=path/'store';(store/'providers').mkdir(parents=True);(store/'chats').mkdir()
    for key in ['quick','awake','notify']:(path/(key+'.json')).write_text('{"on":false}')
    (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned model peer','base_url':f'http://127.0.0.1:{port}/v1','kind':'openai','model':chosen.split(':',1)[-1]}))
    (store/'native-models.json').write_text(json.dumps(models));(store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':chosen,'mode':'ask'}))
    if history:
        (store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':'picker-history','title':'Switching model fixture','model':chosen,'nativeProvider':'custom','folder':str(ui.temporary/'workspace'),'created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
        (store/'chats/picker-history.json').write_text(json.dumps({'version':1,'messages':[{'role':'user','text':'PICKER_ORIGINAL_USER','content':'PICKER_ORIGINAL_USER'},{'role':'assistant','content':'PICKER_ORIGINAL_ASSISTANT'}],'tokens':77}))
    return path
def row(api,name,group='Alpha',context=128000):return {'id':'custom:'+api,'api':api,'name':name,'provider':'custom','group':group,'context':context,'output':8192,'vision':True,'tools':True,'unknownMetadata':{'keep':True}}
def main():
    output=ROOT/'rust/visual/native/model-picker-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            models=[row('alpha'+str(i),'AlphaOne' if i==1 else 'Alpha'+str(i)) for i in range(1,8)]+[row('beta'+str(i),'BetaSix' if i==6 else 'Beta'+str(i),'Beta') for i in range(1,7)]+[row('small','TooSmall','Other',65536)]
            path=profile(ui,'grouped',server.server_port,models,'custom:alpha1');saved=(path/'store/native-models.json').read_bytes();f=state.Flow(ui,report,'model-groups').start('empty',path)
            try:
                controls.click_word(f,'AlphaOne');f.expect_text('Alpha','Selected company begins open');f.expect_text('128K','Rows show advertised context');f.shot('selected-company-open')
                f.keys('Left');f.check('Left collapses the selected model company','AlphaOne' not in f.ocr('company-closed'));f.keys('Right');f.expect_text('AlphaOne','Right expands a company')
                f.keys('End');f.keys('b','e','t','a','s','i','x');f.expect_text('BetaSix','Typeahead opens and finds a model inside a closed company');f.keys('Return')
                state.wait(lambda:state.read(path/'store/native-preferences.json')['model']=='custom:beta6','Keyboard selection did not save canonical model')
                f.check('Selection preserves unknown catalogue metadata without rewriting the cache',(path/'store/native-models.json').read_bytes()==saved)
                f.check('Picker navigation and empty-chat selection make no provider calls',len(Peer.requests)==0);f.shot('keyboard-selection-completed')
            finally:f.close()
            for mode in ['cancel','failure','success','stop']:
                Peer.fail=mode=='failure';Peer.hold=mode=='stop';Peer.release.clear();models=[row('old','OldReader',context=128000),row('new','NewWriter',context=256000)]
                path=profile(ui,'switch-'+mode,server.server_port,models,'custom:old',True);chat=path/'store/chats/picker-history.json';index=path/'store/index.json';before=chat.read_bytes();before_index=index.read_bytes();count=len(Peer.requests);f=state.Flow(ui,report,'switch-'+mode).start('empty',path)
                try:
                    f.click(120,260);before=chat.read_bytes();before_index=index.read_bytes();controls.click_word(f,'OldReader');controls.click_word(f,'NewWriter');f.expect_text('Switch this chat','History requires model-switch confirmation');f.expect_text('NewWriter will compact','A larger next window selects the next model as summarizer');f.shot('confirm')
                    if mode=='cancel':
                        controls.click_word(f,'Cancel');f.check('Cancelling a model switch preserves history, choice, tokens and HTTP count',chat.read_bytes()==before and index.read_bytes()==before_index and len(Peer.requests)==count);continue
                    f.click(800,485);f.shot('after-confirm-click');state.wait(lambda:len(Peer.requests)>count,'Summary did not reach owned peer')
                    f.check('The no-tool summary uses the larger selected model',Peer.requests[-1]['model']=='new' and not Peer.requests[-1].get('tools'))
                    if mode=='failure':
                        f.expect_text('OWNED_SUMMARY_FAILURE','Summary failures are surfaced');f.check('Failed summary preserves original history, tokens and model',chat.read_bytes()==before and index.read_bytes()==before_index)
                    elif mode=='stop':
                        f.click(1058,746);Peer.release.set();time.sleep(.6);f.check('Cancelling an in-flight summary preserves original history and model',chat.read_bytes()==before and index.read_bytes()==before_index)
                    else:
                        state.wait(lambda:state.read(index)['chats'][0]['model']=='custom:new','Successful summary did not switch model');entries=state.read(chat)['messages'];f.check('Successful switch retains full transcript and appends a compact marker',len(entries)==3 and entries[-1]['role']=='compact' and entries[:2]==json.loads(before)['messages']);f.shot('switched')
                finally:Peer.release.set();f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['requests']=Peer.requests;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
