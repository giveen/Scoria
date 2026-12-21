#!/usr/bin/env python3
"""Actual GPUI forks against source-format stores and an owned loopback provider."""
import importlib.util,json,threading,base64,os,sys
from pathlib import Path
from http.server import ThreadingHTTPServer
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('fork_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
spec=importlib.util.spec_from_file_location('fork_workspace',Path(__file__).with_name('smoke-native-workspaces.py'))
workspace=importlib.util.module_from_spec(spec);spec.loader.exec_module(workspace)
def protected_fork(ui,report,server):
    fixture_file=ui.output/'public-original-webcrypto-fixture.json';script=state.original_crypto(ui);source=ROOT/'src/chat/chat-lock.js';state.capture.run(['node',str(script),str(source),'seed',str(fixture_file)],ui.env);fixture=state.read(fixture_file)
    profile=ui.temporary/'protected-fork';store=profile/'store';(store/'chats').mkdir(parents=True);(store/'providers').mkdir();origin='protected-origin'
    (store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'chat','provider':'custom','model':'fork-fixture'}));(store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned fork peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'fork-fixture'}))
    (store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':origin,'title':'Protected source','kind':'chat','lock':fixture['lock'],'folder':str(ui.temporary/'protected-place'),'space':'private-space','model':'fork-fixture','nativeProvider':'custom','created':0,'updated':1}],'folders':[],'home':{'collapsed':False}}));(store/f'chats/{origin}.json').write_text(json.dumps(fixture['chat']))
    decrypt=lambda path:json.loads(state.capture.run(['node',str(script),str(source),'open',str(fixture_file),str(path)],ui.env).stdout)
    f=state.Flow(ui,report,'protected-fork').start('empty',profile)
    try:
        controls.open_saved_chat(f,origin);f.expect_text('Unlock chat','Locked fork source requires its original password');f.check('Locked fork source exposes no message fork action','Fork from here' not in f.ocr('locked-fork'))
        f.replace(600,435,fixture['password']);f.keys('Return');f.expect_text('Original protected body','Original WebCrypto source unlocks before fork');controls.click_word(f,'Fork',min_x=300)
        state.wait(lambda:len(state.read(store/'index.json')['chats'])==2,'Protected fork was not published');branch=state.read(store/'index.json')['chats'][-1];draft=store/f'drafts/{branch["id"]}.json';path=store/f'chats/{branch["id"]}.json'
        f.expect_text('Original protected body','Owning protected fork transfers its unlocked question')
        f.check('Protected fork stores only sealed bodies and pending raw prompt compatible with original WebCrypto','sealed' in state.read(path) and 'sealed' in state.read(draft) and decrypt(draft)['nativeForkPrompt']==fixture['value']['messages'][0] and decrypt(path)['messages'][0]['role']=='fork' and branch.get('kind')=='chat' and branch['title']=='')
        f.close();f.start('empty',profile);controls.open_saved_chat(f,branch['id'],ordinal=1);f.expect_text('Unlock chat','Protected fork remains locked after restart');f.replace(600,435,fixture['password']);f.keys('Return');f.expect_text('Original protected body','Durable protected raw fork prompt restores after restart and unlock');f.shot('pending-after-restart')
        count=len(workspace.Peer.requests);f.keys('Return');state.wait(lambda:len(workspace.Peer.requests)==count+1,'Protected fork question did not reach owned peer');state.wait(lambda:any(message.get('role')=='user' for message in decrypt(path)['messages']),'Protected fork submission was not sealed')
        f.check('Protected fork submission retains ciphertext and no private question in plaintext profile JSON','sealed' in state.read(path) and all(b'Original protected body' not in file.read_bytes() for file in store.rglob('*.json')))
    finally:f.close()
def protected_media_fork(ui,report):
    profile=ui.temporary/'protected-media-fork';store=profile/'store';(store/'chats').mkdir(parents=True);origin='private-picture';name='abcdef0123456789abcd.webp';picture=profile/f'pictures/{origin}/{name}';picture.parent.mkdir(parents=True);Image.new('RGB',(480,300),'#14aa50').save(picture,'WEBP')
    (store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'chat'}));(store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':origin,'title':'Private media source','kind':'chat','folder':str(ui.temporary/'private-media-place'),'space':'private-media-space','created':0,'updated':1}],'folders':[],'home':{'collapsed':False}}))
    body={'version':1,'messages':[{'role':'user','text':'PRIVATE_MEDIA_QUESTION','content':'PRIVATE_MEDIA_QUESTION'},{'role':'assistant','content':'PRIVATE_MEDIA_ANSWER'},{'role':'user','content':[],'nativeGeneratedImages':[{'url':f'ogpic://chat/{origin}/{name}','label':'Private generated image','width':480,'height':300}]},{'role':'assistant','content':'Private image completed'}],'tokens':42};(store/f'chats/{origin}.json').write_text(json.dumps(body))
    f=state.Flow(ui,report,'protected-media-fork').start('empty',profile);password='owned-fork-media-password'
    try:
        controls.open_saved_chat(f,origin);f.expect_text('Private generated image','Owned generated image is visible before protection');controls.open_chat_menu(f,origin);controls.click_word(f,'password');f.replace(600,405,password);f.keys('Return');f.expect_text('Repeat password','Actual protection UI accepts the first fork-media password');f.replace(600,405,password);controls.click_word(f,'Lock',last=True);f.expect_text('Unlock chat','Source picture locks before forking')
        sealed_picture=picture.read_bytes();f.check('Actual protection UI creates OGPS1 source picture bytes',sealed_picture.startswith(b'OGPS1'))
        f.replace(600,435,password);f.keys('Return');f.expect_text('Private generated image','Actual source unlock decrypts its owned image');f.scroll('down',6);controls.click_word(f,'Fork',last=True,min_x=300)
        state.wait(lambda:len(state.read(store/'index.json')['chats'])==2,'Protected image fork did not publish');records=state.read(store/'index.json')['chats'];branch=records[-1];copied=profile/f'pictures/{branch["id"]}/{name}'
        f.check('Protected generated-media fork retains original key envelope and copies opaque OGPS1 bytes',copied.read_bytes()==sealed_picture and branch['lock']['pictures']==records[0]['lock']['pictures'] and branch['title']=='')
        f.close();picture.unlink();f.start('empty',profile);controls.open_saved_chat(f,branch['id'],ordinal=1);f.expect_text('Unlock chat','Protected media fork stays locked after restart');f.replace(600,435,password);f.keys('Return');f.expect_text('Private generated image','Fork image survives removal of its original owned picture file');shot=ui.output/f.shot('independent-protected-media')
        with Image.open(shot).convert('RGB') as image:green=sum(1 for r,g,b in image.get_flattened_data() if r<80 and g>130 and b<130)
        f.check('Independent protected fork image decrypts in memory and remains sealed on disk',green>20000 and copied.read_bytes().startswith(b'OGPS1') and not picture.exists() and all(b'PRIVATE_MEDIA_QUESTION' not in file.read_bytes() and b'PRIVATE_MEDIA_ANSWER' not in file.read_bytes() for file in store.rglob('*.json')))
    finally:f.close()
def image_prompt(ui,report,server):
    profile=ui.temporary/'image-fork';store=profile/'store';(store/'chats').mkdir(parents=True);(store/'providers').mkdir()
    urls=['data:image/png;base64,'+base64.b64encode((ROOT/f'rust/visual/photo-fixtures/photo-{name}.png').read_bytes()).decode() for name in ['one','two']]
    (store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'chat','provider':'custom','model':'fork-fixture'}));(store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned fork peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'fork-fixture'}));(store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':'image-origin','title':'Image fork source','kind':'chat','folder':str(ui.temporary/'image-place'),'space':'image-space','model':'fork-fixture','nativeProvider':'custom','created':0,'updated':1}],'folders':[],'home':{'collapsed':False}}))
    parts=[]
    for name,url in zip(['own-one.png','own-two.png'],urls):parts.extend([{'type':'text','text':f'Image {name}'},{'type':'image_url','image_url':{'url':url}}])
    parts.append({'type':'text','text':'FORK_IMAGE_QUESTION'});entry={'role':'user','text':'FORK_IMAGE_QUESTION','content':parts,'attachments':[{'name':'own-one.png','image':True,'opaque':1},{'name':'own-two.png','image':True,'opaque':2}]};original={'version':1,'messages':[entry,{'role':'assistant','content':'Original two-image answer'}],'tokens':8};(store/'chats/image-origin.json').write_text(json.dumps(original))
    f=state.Flow(ui,report,'image-fork').start('empty',profile)
    def color_pixels(color):
        shot=ui.output/f.shot('find-'+color)
        with Image.open(shot).convert('RGB') as image:
            test=(lambda r,g,b:r>150 and g<80 and b<80) if color=='red' else (lambda r,g,b:r<100 and g<150 and b>150)
            points=[(at%image.width,at//image.width) for at,(r,g,b) in enumerate(image.get_flattened_data()) if test(r,g,b) and (color!='red' or at%image.width<1000)]
        return points
    try:
        controls.open_saved_chat(f,'image-origin');controls.click_word(f,'Fork',min_x=300);state.wait(lambda:len(state.read(store/'index.json')['chats'])==2,'Image fork did not publish');branch=state.read(store/'index.json')['chats'][-1];draft=store/f'drafts/{branch["id"]}.json';f.expect_text('Remove own-one.png','Fork image tray restores embedded source image bytes')
        state.wait(lambda:len(color_pixels('red'))>1000,'Pending fork image tray did not decode its red thumbnail');points=[(x,y) for x,y in color_pixels('red') if y>300];point=((min(x for x,y in points)+max(x for x,y in points))//2,(min(y for x,y in points)+max(y for x,y in points))//2);report['image_viewer_point']=point;f.shot('two-images-before-viewer');f.click(*point);f.expect_text('own-one.png','Pending fork image viewer identifies its first image');f.check('Opening pending photo never removes a saved image',len(state.read(draft)['nativeForkPrompt']['attachments'])==2)
        f.keys('Right');state.wait(lambda:len(color_pixels('blue'))>30000,'Fork image viewer could not navigate to its second saved image');f.check('Fork image viewer navigation retains both owned pending attachments',len(state.read(draft)['nativeForkPrompt']['attachments'])==2);f.shot('viewer-second-image');f.keys('Escape');f.expect_text('Remove own-one.png','Closing fork photo viewer retains the pending image tray')
        controls.click_word(f,'Remove',min_x=300);state.wait(lambda:len(state.read(draft)['nativeForkPrompt']['attachments'])==1,'Image removal did not update the owned durable snapshot')
        f.check('Explicit fork-image removal preserves the other image bytes and opaque metadata',state.read(draft)['nativeForkPrompt']['attachments']==[entry['attachments'][1]] and urls[1] in json.dumps(state.read(draft)) and urls[0] not in json.dumps(state.read(draft)))
        f.close();f.start('empty',profile);controls.open_saved_chat(f,branch['id'],ordinal=1);f.expect_text('Remove own-two.png','Edited fork-image snapshot survives restart')
        def visible_blue_thumbnail():
            with Image.open(ui.output/f.shot('thumbnail-loaded')).convert('RGB') as image:return sum(1 for r,g,b in image.get_flattened_data() if r<100 and g<150 and b>150)>1000
        state.wait(visible_blue_thumbnail,'Restored image fork tray did not decode its cached blue thumbnail');f.check('Restored image fork tray displays decoded cached image pixels',True);f.shot('removed-image-restored');count=len(workspace.Peer.requests);f.keys('Return');state.wait(lambda:len(workspace.Peer.requests)==count+1,'Image fork did not send after restart');path=store/f'chats/{branch["id"]}.json';state.wait(lambda:any(message.get('role')=='user' for message in state.read(path)['messages']),'Image fork question did not save');wire=json.dumps(workspace.Peer.requests[-1]);saved=next(message for message in state.read(path)['messages'] if message['role']=='user')
        f.check('Image fork sends only the retained cached image and preserves original source history',urls[1] in wire and urls[0] not in wire and saved['attachments']==[entry['attachments'][1]] and state.read(store/'chats/image-origin.json')['messages']==original['messages'])
    finally:f.close()
def ambiguous_prompt(ui,report,server):
    profile=ui.temporary/'ambiguous-fork';store=profile/'store';(store/'chats').mkdir(parents=True);(store/'providers').mkdir();origin='ambiguous-origin'
    (store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'chat','provider':'custom','model':'fork-fixture'}));(store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned fork peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'fork-fixture'}));(store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':origin,'title':'Ambiguous fork source','kind':'chat','folder':str(ui.temporary/'ambiguous-place'),'space':'ambiguous-space','model':'fork-fixture','nativeProvider':'custom','created':0,'updated':1}],'folders':[],'home':{'collapsed':False}}))
    entry={'role':'user','text':'AMBIGUOUS_QUESTION','content':'PROVIDER_SPECIFIC_CACHED_LAYOUT','native':{'opaqueSignature':'retain'}};(store/f'chats/{origin}.json').write_text(json.dumps({'version':1,'messages':[entry,{'role':'assistant','content':'Original ambiguous answer'}],'tokens':4}));f=state.Flow(ui,report,'ambiguous-fork').start('empty',profile)
    try:
        controls.open_saved_chat(f,origin);controls.click_word(f,'Fork',min_x=300);state.wait(lambda:len(state.read(store/'index.json')['chats'])==2,'Ambiguous source fork did not preserve its snapshot');branch=state.read(store/'index.json')['chats'][-1];path=store/f'chats/{branch["id"]}.json';draft=store/f'drafts/{branch["id"]}.json';before=state.read(path);count=len(workspace.Peer.requests)
        f.keys('ctrl+a');f.text('EDITED_AMBIGUOUS_QUESTION');f.keys('Return');f.expect_text('cannot be edited safely','Ambiguous cached provider body refuses a lossy edit')
        f.check('Ambiguous fork edit makes no provider request or history mutation and retains its raw snapshot',state.read(path)==before and len(workspace.Peer.requests)==count and state.read(draft)['nativeForkPrompt']==entry);f.shot('safe-rejection')
    finally:f.close()
def main():
    output=ROOT/'rust/visual/native/fork-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};Peer=workspace.Peer;Peer.gate.set()
    server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_FORK_BINARY',str(ROOT/'rust/app/target/debug/scoria'))),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'fork-profile';store=profile/'store';(store/'providers').mkdir(parents=True);(store/'chats').mkdir();(store/'notes').mkdir();(store/'mini').mkdir()
            if '--image-only' in sys.argv:image_prompt(ui,report,server);return
            (store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'chat','provider':'custom','model':'fork-fixture'}))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned fork peer','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'fork-fixture'}))
            origin={'id':'origin','title':'ForkOrigin','kind':'chat','folder':str(ui.temporary/'source-project'),'space':'source-space','model':'fork-fixture','nativeProvider':'custom','created':0,'updated':1}
            (store/'index.json').write_text(json.dumps({'version':1,'chats':[origin],'folders':[],'home':{'collapsed':False}}))
            user={'role':'user','text':'FORK_QUESTION','content':'<file name="saved.txt">\nCACHED_FORK_DOCUMENT\n</file>\n\nFORK_QUESTION','attachments':[{'name':'saved.txt','size':20,'image':False,'opaqueProviderMetadata':{'signature':'keep'}},{'name':'video.mp4','size':123,'video':{'path':'/never/reopen','duration':3}}],'native':{'opaque':'retain'},'at':9}
            messages=[user,{'role':'assistant','content':'FORK_ORIGINAL_ANSWER\n\n![picture](ogpic://chat/origin/0123456789abcdef0123.webp)'}]
            path=store/'chats/origin.json';path.write_text(json.dumps({'version':1,'messages':messages,'tokens':99}));(store/'notes/origin.json').write_text(json.dumps({'version':1,'items':[{'id':1,'text':'Copied note','html':'<b>Copied note</b>'}],'next':2}));(store/'mini/origin.json').write_text(json.dumps({'messages':[{'role':'assistant','content':'Copied mini','opaque':True}],'tokens':12}))
            media=profile/'pictures/origin/0123456789abcdef0123.webp';media.parent.mkdir(parents=True);media.write_bytes((ROOT/'rust/visual/photo-fixtures/photo-one.png').read_bytes())
            f=state.Flow(ui,report,'fork').start('empty',profile)
            def chats():return state.read(store/'index.json')['chats']
            def made(count):
                state.wait(lambda:len(chats())==count,'Native fork was not published');return chats()[-1]
            try:
                controls.open_saved_chat(f,origin['id']);f.shot('initial');controls.click_word(f,'Fork',min_x=300);branch=made(2);forkpath=store/f'chats/{branch["id"]}.json'
                f.expect_text('FORK_QUESTION','User fork restores its unsent question');f.shot('user-question-restored')
                saved=state.read(forkpath);draft=store/f'drafts/{branch["id"]}.json'
                f.check('User fork cuts before its selected question and preserves exact pending raw snapshot',len(saved['messages'])==1 and saved['messages'][0]['role']=='fork' and state.read(draft)['nativeForkPrompt']==user)
                f.check('Fork keeps source kind, private placement/session semantics and original history',branch.get('kind')=='chat' and branch.get('space')=='source-space' and branch['folder']==origin['folder'] and state.read(path)['messages']==messages)
                f.keys('ctrl+a');f.text('EDITED_FORK_QUESTION');f.keys('Return');state.wait(lambda:len(Peer.requests)==1,'Forked user question did not reach peer');state.wait(lambda:any(m.get('content')=='WORKSPACE_RESPONSE_1' for m in state.read(forkpath)['messages']),'Forked reply did not save')
                submitted=next(m for m in state.read(forkpath)['messages'] if m['role']=='user');wire=json.dumps(Peer.requests[0])
                f.check('Edited fork sends cached document bytes without reopening original paths','CACHED_FORK_DOCUMENT' in wire and 'EDITED_FORK_QUESTION' in wire and submitted['attachments']==user['attachments'] and submitted['native']==user['native'])
                f.check('Successful fork submission consumes only its pending snapshot', 'nativeForkPrompt' not in state.read(draft) and state.read(path)['messages']==messages)
                controls.click_word(f,'ForkOrigin',min_x=300);f.expect_text('FORK_ORIGINAL_ANSWER','Fork marker returns to the source');controls.click_word(f,'Fork',last=True,min_x=300);replybranch=made(3);reply=state.read(store/f'chats/{replybranch["id"]}.json')
                copied=profile/f'pictures/{replybranch["id"]}/{media.name}'
                f.check('Assistant fork preserves complete turn and independently copies generated pictures',len(reply['messages'])==3 and all(m.get('forked') for m in reply['messages'][:2]) and f'ogpic://chat/{replybranch["id"]}/' in reply['messages'][1]['content'] and copied.read_bytes()==media.read_bytes())
                f.check('Fork copies rich notes and opaque mini metadata/context tokens',state.read(store/f'notes/{replybranch["id"]}.json')['items'][0]['html']=='<b>Copied note</b>' and state.read(store/f'mini/{replybranch["id"]}.json')['messages'][0]['opaque'] and state.read(store/f'mini/{replybranch["id"]}.json')['tokens']==12)
                f.shot('assistant-fork')
                # Imported branches intentionally share titles. Prepare distinct
                # owned fixture labels across a real restart before menu input,
                # so a context click cannot guess which branch owns the row.
                f.close();snapshot=state.read(store/'index.json')
                for n,item in enumerate(snapshot['chats']):item['title']='OwnedBranch'+str(n)
                (store/'index.json').write_text(json.dumps(snapshot))
                f.start('empty',profile);controls.open_saved_chat(f,replybranch['id']);controls.open_chat_menu(f,replybranch['id']);controls.click_word(f,'Fork',last=True,min_x=300);whole=made(4);whole_body=state.read(store/f'chats/{whole["id"]}.json')
                f.check('Whole chat menu fork retains the full turn and collapses adjacent branch markers',len(whole_body['messages'])==3 and whole_body['messages'][-1]['role']=='fork' and whole_body['messages'][0]['role']=='user')
                Peer.gate.clear();f.text('HELD_FORK_BUSY');f.keys('Return');state.wait(lambda:len(Peer.requests)==2,'Held fork busy request did not start');controls.click_word(f,'Fork',min_x=300)
                f.check('Busy source cannot fork or transfer its running turn',len(chats())==4 and len(Peer.requests)==2);Peer.gate.set()
            finally:f.close()
            protected_fork(ui,report,server)
            protected_media_fork(ui,report)
            image_prompt(ui,report,server)
            ambiguous_prompt(ui,report,server)
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['requests']=Peer.requests;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
