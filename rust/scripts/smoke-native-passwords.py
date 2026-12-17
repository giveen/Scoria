#!/usr/bin/env python3
"""Create and remove native protection, verify original WebCrypto and all side files."""
import importlib.util
import json
import os
from pathlib import Path
import threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

class Peer(BaseHTTPRequestHandler):
    requests=[]
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
        reply=json.dumps({'choices':[{'message':{'content':'Native private reply fixture'},'finish_reason':'stop'}],'usage':{'total_tokens':3}}).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)

def main():
    output=Path(os.environ.get('SCORIA_MENU_OUTPUT',ROOT/'rust/visual/native/passwords-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    password='Native-cipher-fixture-42'
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_MENU_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'password-profile';(profile/'store/providers').mkdir(parents=True)
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'password-fixture','mode':'ask'}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Password mock','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'password-fixture'}))
            f=state.Flow(ui,report,'passwords').start('empty',profile)
            try:
                controls.click_word(f,'anything',min_x=300);f.text('Private creation fixture');f.keys('Return')
                state.wait(lambda:len(Peer.requests)==1,'Initial turn not sent')
                state.wait(lambda:any('Native private reply fixture' in path.read_text() for path in (profile/'store/chats').glob('*.json')),'Initial private conversation not saved')
                chat=state.read(profile/'store/index.json')['chats'][0];chat_id=chat['id'];chat_file=profile/f'store/chats/{chat_id}.json'
                before=state.read(chat_file);side={}
                for kind in ['mini','notes','drafts','record','permissions','helpers']:
                    body={'version':1,'privateField':f'PRIVATE_{kind}_VALUE','unknown':17}
                    if kind=='notes':body.update({'items':[{'id':'n1','text':'Private original note','done':False}],'next':2})
                    if kind=='drafts':body['text']=''
                    side[kind]=body;path=profile/f'store/{kind}/{chat_id}.json';path.parent.mkdir(exist_ok=True);path.write_text(json.dumps(body))
                pictures=profile/f'pictures/{chat_id}';pictures.mkdir(parents=True)
                picture=pictures/'abcdef0123456789abcd.jpg';controls.Image.new('RGB',(8,8),(32,100,200)).save(picture,'JPEG');picture_before=picture.read_bytes()
                controls.open_chat_menu(f,chat_id);controls.click_word(f,'password');f.shot('set-dialog')
                f.text(password);f.keys('Return');f.expect_text('Repeat password','First entry advances to the original confirmation stage')
                f.text('mismatch-value');controls.click_word(f,'Lock',last=True)
                f.expect_text('match','Mismatched passwords are visibly rejected')
                f.check('Mismatched confirmation leaves the original chat unprotected','lock' not in state.read(profile/'store/index.json')['chats'][0] and state.read(chat_file)==before)
                f.keys('Escape');controls.open_chat_menu(f,chat_id);controls.click_word(f,'password')
                f.text(password);f.keys('Return');f.text(password);f.shot('filled-dialog');controls.click_word(f,'Lock',last=True)
                state.wait(lambda:'lock' in state.read(profile/'store/index.json')['chats'][0] and 'sealed' in state.read(chat_file),'Native password creation did not encrypt chat',timeout=30)
                f.expect_text('Unlock chat','Setting a password locks the chat immediately, matching Electron')
                lock=state.read(profile/'store/index.json')['chats'][0]['lock'];fixture=ui.temporary/'public-password-fixture.json';fixture.write_text(json.dumps({'password':password,'lock':lock}))
                original=state.original_crypto(ui)
                decrypt=lambda path:json.loads(state.capture.run(['node',str(original),str(ROOT/'src/chat/chat-lock.js'),'open',str(fixture),str(path)],ui.env).stdout)
                f.check('Original Electron WebCrypto decrypts the native-created conversation',decrypt(chat_file)==before)
                side_results={kind:{'sealed':'sealed' in state.read(profile/f'store/{kind}/{chat_id}.json'),'decoded':decrypt(profile/f'store/{kind}/{chat_id}.json')}for kind in side}
                report['side_results']=side_results
                f.check('Native protection encrypts all six chat-side stores',all(side_results[kind]['sealed'] and side_results[kind]['decoded']==body for kind,body in side.items()),side_results)
                f.check('Native protection seals the real JPEG and hides the clear title',picture.read_bytes().startswith(b'OGPS1') and state.read(profile/'store/index.json')['chats'][0]['title']=='')
                f.shot('created-and-locked')
                f.replace(600,435,password);f.keys('Return')
                f.expect_text('Private creation fixture','Newly protected chat opens with its new password')
                f.shot('created-and-unlocked')
                f.keys('ctrl+n');controls.open_saved_chat(f,chat_id)
                f.expect_text('Unlock chat','Leaving a protected chat drops its unlock key, matching Electron')
                f.check('Leaving a protected chat keeps its conversation encrypted','sealed' in state.read(chat_file))
                f.replace(600,435,password);f.keys('Return')
                f.expect_text('Private creation fixture','Protected chat reopens after returning from another chat')
                f.close();f.start('empty',profile);controls.open_saved_chat(f,chat_id)
                f.expect_text('Unlock chat','Restart drops the newly-created password key')
                f.replace(600,435,password);f.keys('Return')
                f.expect_text('Private creation fixture','Native-created password unlocks after restart')
                controls.open_chat_menu(f,chat_id,row_word='Private');controls.click_word(f,'password');f.shot('remove-dialog')
                controls.click_word(f,'Remove',last=True)
                f.expect_text('Click again','Removing a password presents the original second-click confirmation')
                f.check('First removal click keeps the chat protected','lock' in state.read(profile/'store/index.json')['chats'][0])
                controls.click_word(f,'again',last=True)
                state.wait(lambda:'lock' not in state.read(profile/'store/index.json')['chats'][0],'Removing protection did not finish',timeout=30)
                state.wait(lambda:'messages' in state.read(chat_file),'Unprotected chat was not saved in clear')
                f.check('Removing protection restores conversation and all side-file payloads',state.read(chat_file)['messages']==before['messages'] and all(state.read(profile/f'store/{kind}/{chat_id}.json')==body for kind,body in side.items()))
                f.check('Removing protection restores the exact original JPEG',picture.read_bytes()==picture_before)
                f.expect_text('Private creation fixture','Removing protection keeps the active conversation visible')
                f.click(650,752);f.text('Continue after removing protection');f.keys('Return')
                state.wait(lambda:len(Peer.requests)==2,'Unprotected follow-up turn was not sent')
                state.wait(lambda:len(state.read(chat_file).get('messages',[]))>=4,'Unprotected follow-up did not persist')
                f.check('Follow-up save stays plaintext after the key is discarded','sealed' not in state.read(chat_file) and state.read(chat_file)['messages'][:2]==before['messages'])
                f.check('Password text is absent from every profile JSON file',all(password.encode() not in path.read_bytes() for path in profile.rglob('*.json')))
                f.shot('removed-and-follow-up-saved')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
