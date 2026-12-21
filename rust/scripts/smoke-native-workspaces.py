#!/usr/bin/env python3
"""Owned-provider proof of persistent workspace kind and tool/memory boundaries."""
import importlib.util,json,threading,base64,re,time
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('workspace_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
spec=importlib.util.spec_from_file_location('workspace_attachments',Path(__file__).with_name('smoke-native-attachments.py'))
attachment_fixture=importlib.util.module_from_spec(spec);spec.loader.exec_module(attachment_fixture)
class Peer(BaseHTTPRequestHandler):
    requests=[];gate=threading.Event()
    def log_message(self,*_):pass
    def do_POST(self):
        self.requests.append(json.loads(self.rfile.read(int(self.headers['Content-Length']))));n=len(self.requests);self.gate.wait(20)
        events=[{'type':'response.output_text.delta','item_id':'fixture','delta':f'WORKSPACE_RESPONSE_{n}'},{'type':'response.completed','response':{'usage':{'input_tokens':1,'output_tokens':1,'total_tokens':2}}}]
        data=''.join('data: '+json.dumps(item)+'\n\n' for item in events).encode();self.send_response(200);self.send_header('Content-Type','text/event-stream');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
def names(request):return {t.get('name') or t.get('function',{}).get('name') for t in request.get('tools',[])}
PLAIN_TOOLS={'web_search','fetch_url','memory','notepad','routine','calendar'}
def plain_only(request):return names(request)<=PLAIN_TOOLS and 'read_file' not in names(request)
def memory_only_attachment(f,profile):
    selected=f.ui.temporary/'WORKSPACE_MEMORY_ONLY_FILE.txt';selected.write_text('WORKSPACE_FILE_BYTES_STAY_IN_MEMORY')
    f.click(180,26);f.shot('before-memory-only-picker');f.click(450,511)
    picker=[]
    def locate():
        result=state.capture.run(['xdotool','search','--onlyvisible','--name','^Open File$'],f.ui.env,check=False)
        if result.returncode==0 and result.stdout.strip():picker[:]=result.stdout.strip().splitlines();return True
        return False
    state.wait(locate,'Owned GTK attachment picker did not open')
    state.capture.run(['xdotool','windowfocus','--sync',picker[-1]],f.ui.env);f.keys('ctrl+l');f.text(str(selected));f.keys('Return');state.wait(lambda:not locate(),'Owned GTK picker did not close')
    state.capture.run(['xdotool','windowfocus','--sync',f.window],f.ui.env)
    f.expect_text('WORKSPACE_MEMORY_ONLY_FILE','Selected unsent file is visible')
    controls.click_word(f,'Ask');f.text('AUTOSAVED_WORKSPACE_TEXT');f.shot('typed-autosave');draft=profile/'store/drafts/new-chat.json'
    state.wait(lambda:draft.exists() and state.read(draft).get('text')=='AUTOSAVED_WORKSPACE_TEXT','Source300ms text autosave did not complete')
    f.check('Unsent selected files never enter profile JSON',all(b'WORKSPACE_FILE_BYTES_STAY_IN_MEMORY' not in file.read_bytes() and b'WORKSPACE_MEMORY_ONLY_FILE' not in file.read_bytes() for file in (profile/'store').rglob('*.json')))
    f.click(129,26);f.click(70,26);f.expect_text('WORKSPACE_MEMORY_ONLY_FILE','Workspace navigation restores files from its memory cache')
    f.expect_text('AUTOSAVED_WORKSPACE_TEXT','Workspace navigation restores autosaved text')
    f.shot('memory-only-files')
    f.close();f.start('empty',profile)
    f.expect_text('AUTOSAVED_WORKSPACE_TEXT','Main startup restores its text draft')
    f.check('Memory-only unsent files do not return after restart','WORKSPACE_MEMORY_ONLY_FILE' not in f.ocr('no-unsent-file-after-restart'))
def protected_draft(ui,report,server):
    fixture_file=ui.output/'public-original-webcrypto-fixture.json';script=state.original_crypto(ui);source=ROOT/'src/chat/chat-lock.js'
    state.capture.run(['node',str(script),str(source),'seed',str(fixture_file)],ui.env);fixture=state.read(fixture_file)
    profile=ui.temporary/'protected-workspace';(profile/'store/chats').mkdir(parents=True);(profile/'store/providers').mkdir();chat='protected-workspace'
    (profile/'store/native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'chat','provider':'custom','model':'workspace-fixture'}))
    (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned workspace peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'workspace-fixture'}))
    (profile/'store/index.json').write_text(json.dumps({'version':1,'chats':[{'id':chat,'title':'Protected chat','kind':'chat','lock':fixture['lock'],'folder':str(ui.temporary/'protected-place'),'model':'workspace-fixture','nativeProvider':'custom','created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
    path=profile/f'store/chats/{chat}.json';path.write_text(json.dumps(fixture['chat']));draft=profile/f'store/drafts/{chat}.json';f=state.Flow(ui,report,'protected-workspace').start('empty',profile)
    decrypt=lambda file:json.loads(state.capture.run(['node',str(script),str(source),'open',str(fixture_file),str(file)],ui.env).stdout)
    try:
        controls.open_saved_chat(f,chat);f.replace(600,435,fixture['password']);f.keys('Return');f.expect_text('Private ASCII chat','Original protected plain record unlocks in Chat')
        f.text('SAVED_PROTECTED_WORKSPACE_DRAFT');f.click(129,26)
        state.wait(draft.exists,'Protected workspace draft was not saved');f.check('Workspace switch seals protected draft and original WebCrypto reads it','sealed' in state.read(draft) and decrypt(draft)['text']=='SAVED_PROTECTED_WORKSPACE_DRAFT')
        f.check('Protected draft is absent from every plaintext profile JSON',all(b'SAVED_PROTECTED_WORKSPACE_DRAFT' not in file.read_bytes() for file in (profile/'store').rglob('*.json')))
        f.click(70,26);f.expect_text('Unlock chat','Returning workspace never reopens protected content without its password');f.replace(600,435,fixture['password']);f.keys('Return');f.expect_text('SAVED_PROTECTED_WORKSPACE_DRAFT','Protected workspace draft restores after explicit unlock');f.shot('protected-draft-restored')
        count=len(Peer.requests);f.keys('Return');state.wait(lambda:len(Peer.requests)==count+1,'Restored protected draft did not reach peer');number=count+1
        state.wait(lambda:any(message.get('content')==f'WORKSPACE_RESPONSE_{number}' for message in decrypt(path)['messages']),'Protected workspace response was not sealed')
        f.check('Protected kind chat retains only plain tools and leaves its saved body sealed',plain_only(Peer.requests[-1]) and 'sealed' in state.read(path) and all(b'SAVED_PROTECTED_WORKSPACE_DRAFT' not in file.read_bytes() for file in (profile/'store').rglob('*.json')))
    finally:f.close()
def main():
    output=ROOT/'rust/visual/native/workspace-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    Peer.gate.set();server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start();portals=None
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            portals=attachment_fixture.Smoke(ui,report);portals.isolate_portals()
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'workspace-profile';(profile/'store/providers').mkdir(parents=True);(profile/'store/chats').mkdir();project=ui.temporary/'owned-project';project.mkdir();(project/'AGENTS.md').write_text('WORKSPACE_PROJECT_GUIDE_SENTINEL\n')
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'workspace-fixture','workspace':str(project),'memory':True,'memories':['WORKSPACE_MEMORY_SENTINEL']}))
            (profile/'store/memory.json').write_text(json.dumps({'version':1,'on':True,'next':2,'items':[{'id':'m1','text':'WORKSPACE_MEMORY_SENTINEL','at':0,'by':'user'}]}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned workspace peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'workspace-fixture'}))
            (profile/'store/native-models.json').write_text(json.dumps([{'id':'workspace-fixture','api':'workspace-fixture','provider':'custom','name':'Workspace peer','context':128000,'tools':True}]))
            chats=[{'id':'imported-plain','title':'Imported plain','kind':'chat','folder':str(project),'model':'workspace-fixture','nativeProvider':'custom','created':0,'updated':1},{'id':'imported-agent','title':'Imported agent','folder':str(project),'model':'workspace-fixture','nativeProvider':'custom','memoryOff':True,'created':0,'updated':2}]
            (profile/'store/index.json').write_text(json.dumps({'version':1,'chats':chats,'folders':[{'path':str(project),'name':'Owned project'}],'home':{'collapsed':False}}))
            for kind in ['plain','agent']:(profile/f'store/chats/imported-{kind}.json').write_text(json.dumps({'version':1,'messages':[{'role':'user','text':f'IMPORTED_{kind.upper()}_HISTORY','content':f'IMPORTED_{kind.upper()}_HISTORY'},{'role':'assistant','content':f'IMPORTED_{kind.upper()}_ANSWER'}],'tokens':9}))
            picture='data:image/png;base64,'+base64.b64encode((ROOT/'rust/visual/photo-fixtures/photo-one.png').read_bytes()).decode()
            (profile/'store/drafts').mkdir();(profile/'store/drafts/imported-plain.json').write_text(json.dumps({'version':1,'text':'','future':{'keep':True},'nativeAttachments':[{'name':'draft-photo.png','image':True,'url':picture,'payload':{'type':'image','url':picture},'status':'ready','opaqueProviderData':{'signature':'keep-exact'}}]}))
            f=state.Flow(ui,report,'workspace').start('empty',profile)
            def visible_reply(n,label):
                pattern=re.compile(rf'WORKSPACE[\s_]+RESPONSE[\s_]+{n}\b')
                deadline=time.monotonic()+25;last=''
                while time.monotonic()<deadline:
                    last=f.ocr()
                    if pattern.search(last):f.check(label,True);return last
                    time.sleep(.3)
                raise AssertionError(f'{label}: reply {n} not visible; OCR={last!r}')
            def done(n,temporary=False):
                state.wait(lambda:len(Peer.requests)>=n,f'Workspace request {n} did not reach peer')
                if temporary:visible_reply(n,f'Temporary reply {n} completes')
                else:state.wait(lambda:any(f'WORKSPACE_RESPONSE_{n}' in file.read_text() for file in (profile/'store/chats').glob('*.json')),f'Reply {n} was not saved')
            def send(text,n,temporary=False):f.text(text);f.keys('Return');done(n,temporary)
            try:
                observed=f.ocr('scoria-list');f.check('Scoria filters imported plain records','Imported agent' in observed and 'Imported plain' not in observed)
                f.click(70,26);observed=f.ocr('chat-list');f.check('Chat filters agent records and project rows','Imported plain' in observed and 'Imported agent' not in observed and 'Owned project' not in observed)
                controls.open_saved_chat(f,'imported-plain');f.shot('imported-plain');send('Plain imported question',1)
                wire=json.dumps(Peer.requests[0]);f.check('Imported kind chat gains exact plain tools only, with memory and no project instructions',names(Peer.requests[0])==PLAIN_TOOLS and 'WORKSPACE_PROJECT_GUIDE_SENTINEL' not in wire and 'WORKSPACE_MEMORY_SENTINEL' in wire)
                f.check('Imported plain kind remains saved',next(chat for chat in state.read(profile/'store/index.json')['chats'] if chat['id']=='imported-plain')['kind']=='chat')
                last_user=[message for message in state.read(profile/'store/chats/imported-plain.json')['messages'] if message['role']=='user'][-1]
                f.check('Draft image bytes and opaque attachment data survive restore and send',picture in wire and last_user['attachments'][0]['opaqueProviderData']=={'signature':'keep-exact'} and state.read(profile/'store/drafts/imported-plain.json')['future']=={'keep':True})
                f.click(630,750);f.text('Saved plain draft');f.click(129,26);controls.click_word(f,'Imported',max_x=240);f.shot('imported-agent');send('Agent request',2)
                wire=json.dumps(Peer.requests[1]);f.check('Agent receives tools/project guide while memoryOff suppresses memory','read_file' in names(Peer.requests[1]) and 'WORKSPACE_PROJECT_GUIDE_SENTINEL' in wire and 'WORKSPACE_MEMORY_SENTINEL' not in wire)
                f.click(70,26);f.expect_text('Saved plain draft','Chat restores its last record and unsent draft');f.shot('restored-plain-draft')
                f.click(180,26);send('New plain record',3)
                created=next(chat for chat in state.read(profile/'store/index.json')['chats'] if chat['title']=='New plain record');f.check('New Chat persists plain kind and private placement',created.get('kind')=='chat' and created.get('space') and created['folder']==ui.env['SCORIA_CHATS_HOME'] and created['folder']!=str(project) and plain_only(Peer.requests[2]) and 'web_search' in names(Peer.requests[2]))
                before=state.read(profile/'store/index.json');f.click(213,26);send('TEMPORARY_PLAIN_QUESTION',4,True)
                f.check('Temporary Chat excludes agent tools, notepad, routines and global memory',plain_only(Peer.requests[3]) and not ({'notepad','routine'} & names(Peer.requests[3])) and 'WORKSPACE_MEMORY_SENTINEL' not in json.dumps(Peer.requests[3]))
                f.click(129,26);f.click(213,26);send('TEMPORARY_AGENT_QUESTION',5,True)
                f.check('Temporary Scoria keeps tools but excludes project/global memory','read_file' in names(Peer.requests[4]) and 'WORKSPACE_PROJECT_GUIDE_SENTINEL' not in json.dumps(Peer.requests[4]) and 'WORKSPACE_MEMORY_SENTINEL' not in json.dumps(Peer.requests[4]))
                f.check('Temporary requests leave no chat or prompt in profile JSON',state.read(profile/'store/index.json')==before and all(b'TEMPORARY_PLAIN_QUESTION' not in file.read_bytes() and b'TEMPORARY_AGENT_QUESTION' not in file.read_bytes() for file in (profile/'store').rglob('*.json')))
                f.click(70,26);f.text('Busy plain request');Peer.gate.clear();f.keys('Return');state.wait(lambda:len(Peer.requests)==6,'Held plain request did not start');before_busy=state.read(profile/'store/index.json');busy_chat=next((chat for chat in before_busy['chats'] if chat.get('title')=='Busy plain request'),None);f.check('Busy plain request owns a saved chat record',busy_chat is not None)
                f.click(129,26)
                state.wait(lambda:state.read(profile/'store/native-preferences.json')['nativeWorkspaceMode']=='ghost','Switching workspaces while a reply runs did not switch')
                f.check('Busy workspace switch parks the running turn and keeps its chat record',state.read(profile/'store/index.json')==before_busy and len(Peer.requests)==6)
                f.shot('switched-away-while-busy')
                Peer.gate.set()
                state.wait(lambda:any('WORKSPACE_RESPONSE_6' in file.read_text() for file in (profile/'store/chats').glob('*.json')),'Background turn reply was not saved',timeout=15)
                background_chat=next((file for file in (profile/'store/chats').glob('*.json') if 'WORKSPACE_RESPONSE_6' in file.read_text()),None)
                f.check('Running turn completes in the background while another workspace is shown',background_chat is not None and busy_chat is not None and background_chat.stem==busy_chat['id'] and 'WORKSPACE_RESPONSE_6' not in (profile/'store/chats/imported-agent.json').read_text())
                state.wait(lambda:next((chat for chat in state.read(profile/'store/index.json')['chats'] if chat['id']==busy_chat['id']),{}).get('unread') is True,'Background completion did not mark its chat unread')
                f.check('Background completion persists an unread mark on the chat record',next(chat for chat in state.read(profile/'store/index.json')['chats'] if chat['id']==busy_chat['id']).get('unread') is True)
                f.shot('background-reply-saved')
                f.click(70,26)
                visible_reply(6,'Returning workspace shows the completed background reply')
                state.wait(lambda:not next((chat for chat in state.read(profile/'store/index.json')['chats'] if chat['id']==busy_chat['id']),{}).get('unread'),'Opening the finished chat did not clear its unread mark')
                f.check('Opening a chat clears its saved unread mark',not next(chat for chat in state.read(profile/'store/index.json')['chats'] if chat['id']==busy_chat['id']).get('unread'))
                f.check('Returning to the workspace restores the chat that ran in the background',state.read(profile/'store/native-preferences.json')['nativeWorkspaceMode']=='chat')
                f.shot('busy-owner-completed');f.close();f.start('empty',profile)
                observed=f.ocr('remembered-chat-mode');f.check('Workspace choice survives restart',state.read(profile/'store/native-preferences.json')['nativeWorkspaceMode']=='chat' and 'Imported agent' not in observed)
                f.click(180,26);send('Fresh after restart',7);wire=json.dumps(Peer.requests[-1]);f.check('Fresh draft never replays submitted or other-record drafts',plain_only(Peer.requests[-1]) and all(text not in wire for text in ['Busy plain request','New plain record','Saved plain draft']));f.shot('new-chat-after-restart')
                memory_only_attachment(f,profile)
            finally:
                Peer.gate.set();f.close()
                if portals:
                    portals.cleanup();portals=None
            protected_draft(ui,report,server)
            if portals:
                portals.cleanup();portals=None
    except BaseException as error:report['error']=repr(error);raise
    finally:
        if portals:portals.cleanup()
        server.shutdown();report['requests']=Peer.requests;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
