#!/usr/bin/env python3
"""Owned GPUI Rules compaction, prompt gate and rollback-note integration."""
import importlib.util,json,os,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('compact_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
class Peer(BaseHTTPRequestHandler):
    events=[];chat=None
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        if self.path=='/pre':kind='pre';data=b'KEEP_RULE_SUMMARY_SENTINEL'
        elif self.path=='/post':
            kind='post';data=b'{}'
            body['observed_saved_summary']=any(m.get('role')=='compact'for m in state.read(self.chat,{}).get('messages',[]))
        else:
            summary='You compress a long conversation'in json.dumps(body.get('messages',[]));kind='summary'if summary else'model'
            text='RULE_SUMMARY_RESULT: preserve exact state and paths.'if summary else'Native follow-up complete'
            data=json.dumps({'choices':[{'message':{'role':'assistant','content':text},'finish_reason':'stop'}],'usage':{'total_tokens':3}}).encode()
        self.events.append({'kind':kind,'body':body})
        try:self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
        except(BrokenPipeError,ConnectionResetError):pass
def rule(name,event,actions):return{'id':name,'name':name,'event':event,'then':actions}
def profile(ui,name,port,rules,long=False):
    path=ui.temporary/name;store=path/'store';(store/'providers').mkdir(parents=True);(store/'chats').mkdir();workspace=ui.temporary/('workspace-'+name);workspace.mkdir()
    for key in['quick','awake','notify']:(path/(key+'.json')).write_text('{"on":false}')
    (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'custom:old','mode':'ask','workspace':str(workspace)}))
    (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned compaction peer','kind':'openai','base_url':f'http://127.0.0.1:{port}/v1','model':'old'}))
    models=[{'id':'custom:'+key,'api':key,'name':label,'provider':'custom','group':'Owned','context':size,'output':1800 if long else 8000,'tools':True,'vision':True}for key,label,size in[('old','OldReader',12000 if long else 128000),('new','NewWriter',256000)]]
    (store/'native-models.json').write_text(json.dumps(models));(store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':'proof','title':'Compaction proof','folder':str(workspace),'model':'custom:old','nativeProvider':'custom','created':1,'updated':1}],'folders':[],'home':{'collapsed':False}}))
    originals=[{'role':'user','text':'ORIGINAL_QUESTION','content':('ORIGINAL_LONG_VALUE '*2200)if long else'ORIGINAL_QUESTION','unknown':{'preserved':True}},{'role':'assistant','text':'ORIGINAL_ANSWER','content':'ORIGINAL_ANSWER'}]
    chat=store/'chats/proof.json';chat.write_text(json.dumps({'version':1,'messages':originals,'tokens':20000 if long else 12}))
    hooks=path/'home/Scoria/rules.json';hooks.parent.mkdir(parents=True);hooks.write_text(json.dumps({'version':1,'rules':rules}));return path,chat,originals
def open_chat(flow):controls.open_saved_chat(flow,'proof')
def compact(flow):flow.click(1078,698);controls.click_word(flow,'Compact')
def send(flow,text):controls.click_word(flow,'anything',min_x=400);flow.text(text);flow.keys('Return')
def main():
    output=Path(os.environ.get('SCORIA_COMPACTION_OUTPUT',ROOT/'rust/visual/native/rule-compaction-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_COMPACTION_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;port=server.server_port
            hold=rule('Owned hold','PreCompact',[{'type':'deny','reason':'Keep the original history'}])
            path,chat,_=profile(ui,'manual-block',port,[hold]);Peer.chat=chat;Peer.events=[];f=state.Flow(ui,report,'manual-block').start('empty',path)
            try:
                open_chat(f);before=state.read(chat);compact(f);f.expect_text('Owned hold','Manual PreCompact block is visible');time.sleep(.15)
                f.check('Blocked manual compaction makes no model request and preserves saved history',not Peer.events and state.read(chat)==before);f.shot('blocked')
            finally:f.close()
            hooks=[rule('Instructions','PreCompact',[{'type':'http','url':f'http://127.0.0.1:{port}/pre'}]),rule('Persisted','PostCompact',[{'type':'http','url':f'http://127.0.0.1:{port}/post'}])]
            path,chat,_=profile(ui,'manual-accepted',port,hooks);Peer.chat=chat;Peer.events=[];f=state.Flow(ui,report,'manual-accepted').start('empty',path)
            try:
                open_chat(f);before=state.read(chat)['messages'];compact(f);state.wait(lambda:any(e['kind']=='post'for e in Peer.events),'PostCompact did not run after saving',timeout=25)
                saved=state.read(chat)['messages'];marker=next(m for m in saved if m.get('role')=='compact');summary=next(e['body']for e in Peer.events if e['kind']=='summary')
                f.check('Accepted manual compaction preserves originals and canonical writer metadata',saved[:2]==before and marker['model']=='custom:old'and marker['resume']is True)
                f.check('Rules supply exact summary instructions without model tools','The user\'s rules ask this of the summary: KEEP_RULE_SUMMARY_SENTINEL'in json.dumps(summary)and not summary.get('tools'))
                f.check('PostCompact follows durable summary persistence',[e['kind']for e in Peer.events]==['pre','summary','post']and Peer.events[-1]['body']['observed_saved_summary'])
                f.shot('saved-summary');send(f,'Continue after summary');state.wait(lambda:any(e['kind']=='model'for e in Peer.events),'Follow-up request missing')
                f.check('Next request uses accepted summary context','RULE_SUMMARY_RESULT'in json.dumps(Peer.events[-1]['body']));f.shot('continued')
            finally:f.close()
            gate=rule('Owned prompt gate','UserPromptSubmit',[{'type':'deny','reason':'BLOCK_BEFORE_ANY_SUMMARY'}])
            path,chat,originals=profile(ui,'preturn-gate',port,[gate,*hooks],True);Peer.chat=chat;Peer.events=[];f=state.Flow(ui,report,'preturn-gate').start('empty',path)
            try:
                open_chat(f);send(f,'Blocked automatic question');f.expect_text('BLOCK_BEFORE_ANY_SUMMARY','Prompt gate blocks before automatic compaction');time.sleep(.2)
                f.check('Blocked prompt performs neither PreCompact nor model work',not Peer.events)
                f.check('Blocked pending user is removed while original transcript remains',state.read(chat)['messages'][:2]==originals and all(m.get('text')!='Blocked automatic question'for m in state.read(chat)['messages']))
                f.shot('prompt-gate')
            finally:f.close()
            path,chat,_=profile(ui,'switch-block',port,[hold,rule('Model context','PostModelSwitch',[{'type':'context','text':'MODEL_SWITCH_NOTE:{to_model}'}])]);Peer.chat=chat;Peer.events=[];f=state.Flow(ui,report,'switch-block').start('empty',path)
            try:
                open_chat(f);before=state.read(chat);controls.click_word(f,'OldReader');controls.click_word(f,'NewWriter');f.expect_text('Switch this chat','Model change requests compaction confirmation');controls.click_word(f,'switch',last=True,min_x=700)
                f.expect_text('Owned hold','Model-switch summary can be blocked');time.sleep(.25)
                f.check('Blocked model-switch preserves model/history without model requests',state.read(path/'store/index.json')['chats'][0]['model']=='custom:old'and state.read(chat)==before and not Peer.events)
                f.shot('switch-rollback');send(f,'Read the switch note');state.wait(lambda:any(e['kind']=='model'for e in Peer.events),'Next prompt did not reach peer')
                body=next(e['body']for e in Peer.events if e['kind']=='model');f.check('Independent PostModelSwitch note survives rollback and joins next prompt',body['model']=='old'and'MODEL_SWITCH_NOTE:new'in json.dumps(body))
                f.shot('switch-note-consumed')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['last_events']=Peer.events;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
