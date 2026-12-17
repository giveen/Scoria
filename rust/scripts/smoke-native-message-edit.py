#!/usr/bin/env python3
"""Physical edit/regenerate against an owned free local Responses peer."""
import importlib.util,json,os,threading,time
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('edit_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

class Peer(BaseHTTPRequestHandler):
    requests=[]
    gate=threading.Event()
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
        self.gate.wait(15)
        events=[{'type':'response.output_text.delta','item_id':'fixture','delta':'MESSAGE_ACTION_RESPONSE_COMPLETED'},{'type':'response.completed','response':{'usage':{'input_tokens':1,'output_tokens':1,'total_tokens':2}}}]
        data=''.join('data: '+json.dumps(event)+'\n\n' for event in events).encode()
        self.send_response(200);self.send_header('Content-Type','text/event-stream');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)

def protected_edit(ui,report,server):
    fixture_file=ui.output/'public-original-webcrypto-fixture.json';script=state.original_crypto(ui);original=ROOT/'src/chat/chat-lock.js'
    state.capture.run(['node',str(script),str(original),'seed',str(fixture_file)],ui.env);fixture=state.read(fixture_file)
    profile=ui.temporary/'protected-edit';(profile/'store/chats').mkdir(parents=True);(profile/'store/providers').mkdir()
    chat='protected-message-edit'
    (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'edit-fixture'}))
    (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned message peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'edit-fixture'}))
    (profile/'store/index.json').write_text(json.dumps({'version':1,'chats':[{'id':chat,'title':'Protected chat','lock':fixture['lock'],'folder':str(ui.temporary/'protected-workspace'),'model':'edit-fixture','nativeProvider':'custom','created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
    path=profile/f'store/chats/{chat}.json';path.write_text(json.dumps(fixture['chat']));initial=path.read_bytes();initial_requests=len(Peer.requests)
    f=state.Flow(ui,report,'protected-message-edit').start('empty',profile)
    try:
        controls.open_saved_chat(f,chat);f.expect_text('Unlock chat','Protected message edits require the original password')
        observed=f.ocr('locked-actions');f.check('Locked chat exposes no edit or regeneration controls','Regenerate' not in observed and 'Original protected body' not in observed)
        f.check('Locked chat preserves its original ciphertext and makes no request',path.read_bytes()==initial and len(Peer.requests)==initial_requests)
        f.replace(600,435,fixture['password']);f.keys('Return');f.expect_text('Private ASCII chat','Original protected fixture unlocks for editing')
        controls.click_word(f,'Edit',min_x=300);f.text('PROTECTED_EDITED_QUESTION');controls.click_word(f,'Save',min_x=300)
        def decrypt():return json.loads(state.capture.run(['node',str(script),str(original),'open',str(fixture_file),str(path)],ui.env).stdout)
        state.wait(lambda:decrypt()['messages'][0].get('text')=='PROTECTED_EDITED_QUESTION' and any(m.get('content')=='MESSAGE_ACTION_RESPONSE_COMPLETED' for m in decrypt()['messages']),'Original WebCrypto could not read protected edited reply')
        f.check('Edited protected chat stays sealed and original WebCrypto decrypts its new answer','sealed' in state.read(path) and 'messages' not in state.read(path) and all(b'PROTECTED_EDITED_QUESTION' not in file.read_bytes() for file in (profile/'store').rglob('*.json')))
        controls.click_word(f,'Edit',min_x=300);f.text('DISCARDED_PRIVATE_EDITOR');controls.open_chat_menu(f,chat,row_word='Private');controls.click_word(f,'Lock',last=True,min_x=300)
        controls.open_saved_chat(f,chat);f.expect_text('Unlock chat','Relocking clears the protected message editor and key');f.shot('relocked-editor-cleared')
    finally:f.close()

def attachment_controls(ui,report,server):
    picture='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLbtAAAAABJRU5ErkJggg=='
    for image in [False,True]:
        kind='image' if image else 'file';profile=ui.temporary/f'{kind}-edit';(profile/'store/chats').mkdir(parents=True);(profile/'store/providers').mkdir()
        chat=f'attachment-{kind}'
        (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'edit-fixture'}))
        (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned message peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'edit-fixture'}))
        (profile/'store/index.json').write_text(json.dumps({'version':1,'chats':[{'id':chat,'title':'Attachment controls','folder':str(ui.temporary/f'{kind}-workspace'),'model':'edit-fixture','nativeProvider':'custom','created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
        entry={'role':'user','text':'ATTACHMENT_QUESTION','content':[{'type':'text','text':'ATTACHMENT_QUESTION'},{'type':'image_url','image_url':{'url':picture}}] if image else 'ATTACHMENT_QUESTION','at':1797379200000,'attachments':[{'name':'original.png' if image else 'original.pdf','image':image,'path':'/not-existing/never-reopen','originalMetadata':'keep'}]}
        path=profile/f'store/chats/{chat}.json';path.write_text(json.dumps({'version':1,'messages':[entry,{'role':'assistant','content':'Original attachment answer'}],'tokens':9}));before=path.read_bytes();count=len(Peer.requests)
        f=state.Flow(ui,report,f'{kind}-message-controls').start('empty',profile)
        try:
            controls.open_saved_chat(f,chat);observed=f.ocr('attachment-controls')
            if not image:
                f.check('Saved file attachments offer neither Edit nor Regenerate','Regenerate' not in observed and 'Edit' not in observed and path.read_bytes()==before and len(Peer.requests)==count)
            else:
                controls.click_word(f,'Edit',min_x=300);f.text('EDITED_IMAGE_QUESTION');controls.click_word(f,'Save',min_x=300)
                state.wait(lambda:len(Peer.requests)==count+1,'Saved image edit never reached owned peer')
                state.wait(lambda:any(m.get('content')=='MESSAGE_ACTION_RESPONSE_COMPLETED' for m in state.read(path)['messages']),'Saved image edit reply was not persisted')
                saved=state.read(path)['messages'][0];wire=json.dumps(Peer.requests[-1])
                f.check('Original saved image bytes survive edit without reopening its missing source path',picture in wire and 'EDITED_IMAGE_QUESTION' in wire and saved['attachments'][0]['originalMetadata']=='keep' and saved['at']==entry['at'])
                f.shot('saved-image-edit-completed')
        finally:f.close()
        if image:
            (profile/'store/native-preferences.json').write_text('{ invalid preferences')
            before={str(file.relative_to(profile)):file.read_bytes() for file in (profile/'store').rglob('*.json')};count=len(Peer.requests)
            f=state.Flow(ui,report,'read-only-message-controls').start('empty',profile)
            try:
                controls.open_saved_chat(f,chat);controls.click_word(f,'Edit',min_x=300);f.expect_text('unavailable','Read-only profile blocks opening a destructive message editor')
                controls.click_word(f,'Regenerate',min_x=300)
                f.check('Read-only edit/regenerate leave every stored byte and provider untouched',len(Peer.requests)==count and before=={str(file.relative_to(profile)):file.read_bytes() for file in (profile/'store').rglob('*.json')})
                f.shot('read-only-actions-rejected')
            finally:f.close()

def readiness_controls(ui,report,server):
    for kind in ['missing-provider','missing-model','missing-key','empty-address','invalid-address']:
        profile=ui.temporary/kind;(profile/'store/providers').mkdir(parents=True);(profile/'store/chats').mkdir()
        provider='not-registered' if kind=='missing-provider' else 'custom';model='' if kind=='missing-model' else 'edit-fixture';chat='readiness-fixture'
        (profile/'store/native-preferences.json').write_text(json.dumps({'provider':provider,'model':model}))
        # Invented credential ID + absent private D-Bus prevent accessing any real
        # provider's OS credential. Empty successful lookup is covered in Rust too.
        config_id='scoria-isolated-missing-key-fixture' if kind=='missing-key' else 'custom'
        address='' if kind=='empty-address' else f'http://127.0.0.1:{server.server_port}/v1?invalid=query' if kind=='invalid-address' else f'http://127.0.0.1:{server.server_port}/v1'
        (profile/'store/providers/custom.json').write_text(json.dumps({'id':config_id,'name':'Owned readiness peer','kind':'responses','base_url':address,'model':model}))
        (profile/'store/index.json').write_text(json.dumps({'version':1,'chats':[{'id':chat,'title':'Readiness controls','folder':str(ui.temporary/f'{kind}-workspace'),'model':model,'nativeProvider':provider,'created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
        path=profile/f'store/chats/{chat}.json';messages=[{'role':'user','text':'READINESS_ORIGINAL','content':'READINESS_ORIGINAL'},{'role':'assistant','content':'READINESS_TAIL'},{'role':'user','text':'READINESS_LATER','content':'READINESS_LATER'},{'role':'assistant','content':'READINESS_LATER_TAIL'}];path.write_text(json.dumps({'version':1,'messages':messages,'tokens':999}))
        f=state.Flow(ui,report,kind).start('empty',profile)
        try:
            controls.open_saved_chat(f,chat);f.click(630,750);f.text('Readiness draft remains');before=state.read(path);count=len(Peer.requests)
            controls.click_word(f,'Regenerate',min_x=300);time.sleep(.2)
            f.check(f'{kind} regeneration preserves every message, token count and provider',state.read(path)==before and len(Peer.requests)==count)
            f.keys('Escape');f.expect_text('Readiness draft remains',f'{kind} rejection preserves the unsent draft')
            controls.click_word(f,'Edit',min_x=300);f.text('BLOCKED_EDIT');controls.click_word(f,'Save',min_x=300);time.sleep(.2)
            f.check(f'{kind} edit preserves the original tail and makes no request',state.read(path)==before and len(Peer.requests)==count)
            f.shot('unready-resend-preserved');f.keys('Escape')
        finally:f.close()

def occlusion_controls(ui,report,server):
    profile=ui.temporary/'occlusion-message-controls';(profile/'store/providers').mkdir(parents=True);(profile/'store/chats').mkdir()
    chat='occlusion-fixture';model='edit-fixture'
    (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':model}))
    (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned occlusion peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':model}))
    (profile/'store/index.json').write_text(json.dumps({'version':1,'chats':[{'id':chat,'title':'Occlusion controls','folder':str(ui.temporary/'occlusion-workspace'),'model':model,'nativeProvider':'custom','created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
    path=profile/f'store/chats/{chat}.json';path.write_text(json.dumps({'version':1,'messages':[{'role':'user','text':'OCCLUDED_QUESTION','content':'OCCLUDED_QUESTION'},{'role':'assistant','content':'OCCLUDED_TAIL'}],'tokens':99}))
    f=state.Flow(ui,report,'occluded-message-actions').start('empty',profile)
    try:
        controls.open_saved_chat(f,chat)
        points={name:controls.word_point(f,name,min_x=300) for name in ['Edit','Regenerate']}
        before=path.read_bytes();count=len(Peer.requests);observations=[]
        for cover in ['Settings','Chat menu']:
            passed=True
            for name,point in points.items():
                f.click(84,808) if cover=='Settings' else controls.open_chat_menu(f,chat)
                if cover=='Settings':f.expect_text('General','Settings is visible over the message controls')
                f.shot(f'{cover.lower().replace(" ","-")}-covers-{name.lower()}')
                f.click(*point);time.sleep(.3)
                observed=f.ocr(f'{cover.lower().replace(" ","-")}-after-covered-{name.lower()}')
                no_editor='resend' not in observed.casefold()
                still_covered='General' in observed if cover=='Settings' else 'unpin' in observed.casefold()
                if still_covered:
                    # Close only the still-visible cover. A second Escape could
                    # conceal a wrongly opened editor and make this test lie.
                    f.keys('Escape');observed=f.ocr(f'{cover.lower().replace(" ","-")}-revealed-{name.lower()}')
                    no_editor=no_editor and 'resend' not in observed.casefold()
                ok=path.read_bytes()==before and len(Peer.requests)==count and no_editor
                observations.append({'cover':cover,'underlying_action':name,'point':point,'history_unchanged':path.read_bytes()==before,'no_request':len(Peer.requests)==count,'no_editor':no_editor})
                passed=passed and ok
                f.keys('Escape')
            f.check(f'{cover} occludes underlying Edit and Regenerate without opening an editor, request or history mutation',passed)
        report['occlusion']=observations
    finally:f.close()

def main():
    output=Path(os.environ.get('SCORIA_MENU_OUTPUT',ROOT/'rust/visual/native/message-edit-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};Peer.gate.set();server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_MENU_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'edit-profile';(profile/'store/providers').mkdir(parents=True);(profile/'store/chats').mkdir()
            chat='message-edit-fixture';path=profile/f'store/chats/{chat}.json'
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'edit-fixture','effort':'high'}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned message peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'edit-fixture'}))
            (profile/'store/index.json').write_text(json.dumps({'version':1,'chats':[{'id':chat,'title':'Message actions fixture','folder':str(ui.temporary/'workspace'),'model':'edit-fixture','nativeProvider':'custom','created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
            original={'role':'user','text':'ORIGINAL_QUESTION','content':'ORIGINAL_QUESTION','at':1797379200000,'customMetadata':{'preserve':True}}
            messages=[original,{'role':'assistant','content':'OLD_ASSISTANT_RESPONSE'},{'role':'user','text':'LATER_QUESTION','content':'LATER_QUESTION'},{'role':'assistant','content':'LATER_ASSISTANT_RESPONSE'}]
            path.write_text(json.dumps({'version':1,'messages':messages,'tokens':9}))
            f=state.Flow(ui,report,'message-edit').start('empty',profile)
            try:
                controls.open_saved_chat(f,chat);f.shot('initial-actions')
                f.click(630,750);f.text('Unsent draft stays')
                controls.click_word(f,'Regenerate',min_x=300)
                state.wait(lambda:len(Peer.requests)==1,'Regeneration never reached owned local peer')
                state.wait(lambda:'MESSAGE_ACTION_RESPONSE_COMPLETED' in path.read_text(),'Regenerated answer was not saved')
                saved=state.read(path)['messages'];wire=json.dumps(Peer.requests[0])
                f.check('Regenerate sends the original question and removes all later history','ORIGINAL_QUESTION' in wire and all(text not in wire for text in ['OLD_ASSISTANT_RESPONSE','LATER_QUESTION','LATER_ASSISTANT_RESPONSE']) and len([m for m in saved if m['role']=='user'])==1)
                f.check('Regenerate preserves original timestamp and unknown user metadata',saved[0]['at']==original['at'] and saved[0]['customMetadata']==original['customMetadata'])
                f.expect_text('Unsent draft stays','Regeneration preserves the unsent composer draft')
                f.shot('regenerated')
                before=path.read_bytes();count=len(Peer.requests)
                controls.click_word(f,'Edit',min_x=300);f.text('CANCELLED_EDIT');f.shot('edit-selected-text');controls.click_word(f,'Cancel',min_x=300)
                f.check('Cancelling selected-text edit leaves history and provider untouched',path.read_bytes()==before and len(Peer.requests)==count)
                controls.click_word(f,'Edit',min_x=300);f.text('   ');controls.click_word(f,'Save',min_x=300)
                f.check('Blank edit cancels without deleting later messages',path.read_bytes()==before and len(Peer.requests)==count)
                controls.click_word(f,'Edit',min_x=300);controls.click_word(f,'Save',min_x=300)
                f.check('Unchanged edit cancels without a provider request',path.read_bytes()==before and len(Peer.requests)==count)
                controls.click_word(f,'Edit',min_x=300);f.text('EDITED_QUESTION');f.shot('edited-before-send');Peer.gate.clear();controls.click_word(f,'Save',min_x=300)
                state.wait(lambda:len(Peer.requests)==count+1,'Edited question never reached owned peer')
                busy_before=path.read_bytes()
                f.check('Resend recomputes retained-history tokens before the held provider response',state.read(path)['tokens']==5)
                controls.click_word(f,'Regenerate',min_x=300)
                f.expect_text('current work','Busy regeneration keeps the running turn owner')
                f.check('Busy regenerate does not mutate history or start/cancel another provider turn',len(Peer.requests)==count+1 and path.read_bytes()==busy_before)
                f.shot('busy-regeneration-rejected');Peer.gate.set()
                state.wait(lambda:state.read(path)['messages'][0].get('text')=='EDITED_QUESTION' and any(m.get('content')=='MESSAGE_ACTION_RESPONSE_COMPLETED' for m in state.read(path)['messages']),'Edited answer was not saved')
                saved=state.read(path)['messages'];wire=json.dumps(Peer.requests[-1])
                f.check('Edit replaces selected text and reuses the original user entry','EDITED_QUESTION' in wire and 'ORIGINAL_QUESTION' not in wire and len([m for m in saved if m['role']=='user'])==1 and saved[0]['at']==original['at'] and saved[0]['customMetadata']==original['customMetadata'])
                f.expect_text('Unsent draft stays','Editing and resending preserve the unsent composer draft')
                f.shot('edited-completed')
            finally:Peer.gate.set();f.close()
            protected_edit(ui,report,server)
            attachment_controls(ui,report,server)
            readiness_controls(ui,report,server)
            occlusion_controls(ui,report,server)
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['requests']=Peer.requests;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
