#!/usr/bin/env python3
"""Real owned native ask_user cards, worker replies and persisted records."""
import importlib.util,json,os,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('ask_controls',Path(__file__).with_name('smoke-native-controls.py'));controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
QUESTIONS=json.loads((ROOT/'rust/visual/fixtures/ask-user.json').read_text())['questions']
class Peer(BaseHTTPRequestHandler):
    events=[];mode='single'
    def log_message(self,*_):pass
    def do_GET(self):
        self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(b'{"data":[]}')
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        if self.path=='/notice':
            self.events.append({'kind':'notice','body':body});data=b'{}'
        else:
            self.events.append({'kind':'model','body':body})
            if body['messages'][-1]['role']=='tool':message={'role':'assistant','content':'QUESTION_COMPLETED'};finish='stop'
            else:message={'role':'assistant','content':'Please choose how to continue.','tool_calls':[{'id':'owned-question','type':'function','function':{'name':'ask_user','arguments':json.dumps({'questions':QUESTIONS if self.mode=='deck'else QUESTIONS[:1]})}}]};finish='tool_calls'
            data=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':3}}).encode()
        try:self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
        except(BrokenPipeError,ConnectionResetError):pass
def profile(ui,name,port):
    path=ui.temporary/name;store=path/'store';(store/'providers').mkdir(parents=True);(store/'chats').mkdir();workspace=ui.temporary/('workspace-'+name);workspace.mkdir()
    for key in ['quick','awake','notify']:(path/(key+'.json')).write_text('{"on":false}')
    (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'custom:ask-fixture','mode':'ask','workspace':str(workspace)}))
    (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned questions','kind':'openai','base_url':f'http://127.0.0.1:{port}/v1','model':'ask-fixture'}))
    (store/'native-models.json').write_text(json.dumps([{'id':'custom:ask-fixture','api':'ask-fixture','name':'Owned question model','provider':'custom','context':128000,'tools':True,'vision':True}]))
    (store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':'proof','title':'Owned questions','folder':str(workspace),'model':'custom:ask-fixture','nativeProvider':'custom','created':1,'updated':1}],'folders':[],'home':{'collapsed':False}}))
    chat=store/'chats/proof.json';chat.write_text(json.dumps({'version':1,'messages':[],'tokens':0}))
    hooks=path/'home/Scoria/rules.json';hooks.parent.mkdir(parents=True);hooks.write_text(json.dumps({'version':1,'rules':[{'id':'notice','name':'Owned notification','event':'Notification','then':[{'type':'http','url':f'http://127.0.0.1:{port}/notice'}]}]}))
    return path,chat
def start(ui,report,name,port,mode):
    Peer.events=[];Peer.mode=mode;path,chat=profile(ui,name,port);flow=state.Flow(ui,report,name).start('empty',path)
    controls.open_saved_chat(flow,'proof');controls.click_word(flow,'anything',min_x=300);flow.text('Help me choose an output format.');flow.keys('Return');flow.expect_text('Which output format','Real ask_user request opens the native card');return flow,chat
def records(chat):return[m['nativeAsked']for m in state.read(chat,{}).get('messages',[])if'nativeAsked'in m]
def complete(flow,chat):state.wait(lambda:bool(records(chat)),'Question answers were not saved');flow.expect_text('QUESTION_COMPLETED','Model continues after actual user response')
def main():
    output=Path(os.environ.get('SCORIA_ASK_OUTPUT',ROOT/'rust/visual/native/ask-smoke'));output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    server=ThreadingHTTPServer(('127.0.0.1',0),Peer);thread=threading.Thread(target=server.serve_forever);thread.start()
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_ASK_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;port=server.server_port
            f,chat=start(ui,report,'single',port,'single')
            try:
                f.shot('single');old=controls.word_point(f,'Markdown',min_x=350);controls.click_word(f,'Settings',max_x=240);f.click(*old);f.keys('2');f.check('Covered card does not take choices through Settings',not records(chat)and len([e for e in Peer.events if e['kind']=='model'])==1);f.keys('Escape');f.expect_text('Which output format','Closing Settings restores the question');f.text('Use a concise summary');f.keys('2');f.expect_text('summary2','Nonempty own text keeps numeric keys as text');f.keys('ctrl+a');f.text('Use a concise summary');f.shot('own-text');f.keys('Return');complete(f,chat)
                f.check('Single own text is a real typed answer',records(chat)[0][0]['answer']=='Use a concise summary');f.shot('record')
                model=[e['body']for e in Peer.events if e['kind']=='model'];f.check('Model receives exact Source own-text report and app metadata stays private','Wrote in their own words: "Use a concise summary"'in model[-1]['messages'][-1]['content']and'nativeAsked'not in json.dumps(model[-1]))
                f.close();saved=state.read(chat);saved['messages'].append({'role':'asked','items':[{'header':'Imported','question':'Source retained question','answer':'Imported Source answer'}],'unknown':{'preserved':True}});chat.write_text(json.dumps(saved));f.start('empty',f.profile);controls.open_saved_chat(f,'proof');f.expect_text('Use a concise summary','Persisted answer pill survives restart');f.expect_text('Imported Source answer','Original Source asked-role records render after import')
            finally:f.close()
            Peer.events=[];Peer.mode='single';path,chat=profile(ui,'protected',port);chat.write_text(json.dumps({'version':1,'messages':[{'role':'user','text':'Protected original','content':'Protected original'},{'role':'assistant','text':'Owned original answer','content':'Owned original answer'}],'tokens':3}));f=state.Flow(ui,report,'protected').start('empty',path)
            try:
                controls.open_saved_chat(f,'proof');f.expect_text('Protected original','Owned protected fixture starts with its saved transcript');controls.open_chat_menu(f,'proof');controls.click_word(f,'password');f.replace(600,405,'owned-ask-password');f.keys('Return');f.expect_text('Repeat password','Actual protection UI accepts initial password');f.replace(600,405,'owned-ask-password');controls.click_word(f,'Lock',last=True);f.expect_text('Unlock chat','Actual protection UI seals the chat');f.replace(600,435,'owned-ask-password');f.keys('Return');f.expect_text('Protected original','Actual unlock restores the protected transcript');controls.click_word(f,'anything',min_x=300);f.text('Help me choose an output format.');f.keys('Return');f.expect_text('Which output format','Unlocked protected owner can receive a question');f.text('Owned protected answer');f.keys('Return');f.expect_text('QUESTION_COMPLETED','Protected question continues after the typed answer');f.expect_text('Owned protected answer','Protected answered pill is visible only while unlocked');f.check('Protected answer metadata is sealed without plaintext storage','Owned protected answer'not in chat.read_text()and 'nativeAsked'not in chat.read_text());f.shot('protected-record');controls.open_chat_menu(f,'proof',row_word='Owned');controls.click_word(f,'Lock',last=True);controls.open_saved_chat(f,'proof');f.expect_text('Unlock chat','Relock hides the completed private answer pills')
            finally:f.close()
            f,chat=start(ui,report,'quit',port,'single')
            try:
                f.keys('ctrl+q');state.wait(lambda:f.process.poll()is not None,'Quit left the question worker alive',timeout=10);f.check('Actual Quit cancels the owned question wait without a record or followup request',not records(chat)and len([e for e in Peer.events if e['kind']=='model'])==1)
            finally:f.close()
            f,chat=start(ui,report,'deck',port,'deck')
            try:
                f.shot('deck');f.keys('1');f.expect_text('Which checks','Numeric single-choice advances after the Source beat');f.shot('multiple');f.keys('1','3');f.text('Keep the checks local');f.shot('multiple-selected');f.keys('Return');f.expect_text('What should happen','Multi-select advances with Enter')
                f.keys('shift+Tab','shift+Tab','shift+Tab','Return');f.expect_text('Which checks','Back returns to prior question');f.expect_text('Keep the checks local','Back preserves own words');f.keys('7');f.expect_text('local7','Multi-select free text keeps numeric input beside selected options');f.keys('ctrl+a');f.text('Keep the checks local')
                f.keys('Return');f.expect_text('What should happen','Forward restores the next card');controls.click_word(f,'Skip',last=True,min_x=700);complete(f,chat)
                answer=records(chat)[0];f.check('Single, sorted multi-select and skipped records match Source',[item['answer']for item in answer]==['Markdown','Tests, Build, Keep the checks local','']);f.shot('deck-record')
                f.check('Notification Rules fire without OS toast preferences',any(e['kind']=='notice'and e['body'].get('notification_type')=='agent_needs_input'for e in Peer.events))
            finally:f.close()
            f,chat=start(ui,report,'skip',port,'single')
            try:
                controls.click_word(f,'Skip',last=True,min_x=700);complete(f,chat);f.check('Explicit Skip records empty answer',records(chat)[0][0]['answer']=='')
                model=[e['body']for e in Peer.events if e['kind']=='model'];f.check('All-skipped model response is exact Source instruction',model[-1]['messages'][-1]['content'].startswith('The user skipped the question without answering.'))
            finally:f.close()
            f,chat=start(ui,report,'stop',port,'single')
            try:
                old=controls.word_point(f,'Markdown',min_x=350);controls.click_word(f,'End',last=True,min_x=700);state.wait(lambda:'cancelled'in f.ocr().casefold(),'Stopped question worker did not exit');time.sleep(.2);f.click(*old);f.check('Stop cancels the owned waiter without answer metadata or another model call',not records(chat)and len([e for e in Peer.events if e['kind']=='model'])==1);f.shot('cancelled')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();server.server_close();thread.join();report['last_events']=Peer.events;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
