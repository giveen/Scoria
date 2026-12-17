#!/usr/bin/env python3
"""Actual Home/project/routine grouping, preview ownership, folds and split drops."""
import base64,importlib.util,json,threading,time
from datetime import datetime,timedelta
from http.server import ThreadingHTTPServer
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('sidebar_controls',Path(__file__).with_name('smoke-native-controls.py'));controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
spec=importlib.util.spec_from_file_location('sidebar_workspace',Path(__file__).with_name('smoke-native-workspaces.py'));workspace=importlib.util.module_from_spec(spec);spec.loader.exec_module(workspace)
def left_point(flow,word):
    point=controls.word_point(flow,word)
    if point[0]>=240:raise AssertionError('Sidebar label was outside sidebar: '+word)
    return point
def scroll(flow,down=True,count=12):state.capture.run(['xdotool','mousemove','--window',flow.window,'120','650','click','--repeat',str(count),'--delay','40','5' if down else '4'],flow.ui.env)
def search(flow,text):
    flow.keys('ctrl+k');_,top=controls.word_point(flow,'Search',min_x=300);flow.click(600,top+50);flow.keys('ctrl+a');flow.keys('BackSpace')
    if text:flow.text(text)
    flow.keys('Escape')
def main():
    output=ROOT/'rust/visual/native/sidebar-sections-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};workspace.Peer.gate.set();peer=ThreadingHTTPServer(('127.0.0.1',0),workspace.Peer);threading.Thread(target=peer.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'sidebar-profile';store=profile/'store';(store/'chats').mkdir(parents=True);(store/'providers').mkdir();alpha=ui.temporary/'AlphaProject';beta=ui.temporary/'BetaProject';empty=ui.temporary/'EmptyProject'
            for folder in [alpha,beta,empty]:folder.mkdir();(folder/'keep.txt').write_text('Actual project bytes stay untouched')
            image=ui.temporary/'public-green.png';Image.new('RGB',(80,40),'#10b050').save(image);url='data:image/png;base64,'+base64.b64encode(image.read_bytes()).decode();now=int(time.time()*1000)
            chats=[]
            def add(id,title,age,**extra):
                chat={'id':id,'title':title,'folder':str(ui.temporary/('private-'+id)),'space':id,'created':0,'updated':1_700_000_000_000-age,'model':'sidebar-fixture','nativeProvider':'custom',**extra};chats.append(chat);(store/f'chats/{id}.json').write_text(json.dumps({'version':1,'messages':[{'role':'user','text':'USER_ONLY_WORDS','content':'USER_ONLY_WORDS'}],'tokens':1}))
            for n,name in enumerate(['One','Two','Three','Four','Five','Six','Seven'],1):add('home-'+str(n),'Home'+name,n*100_000)
            add('home-child','ChildSix',650_000,fork='home-6');add('protected','',1,pinned=True,lock={'fixture':'never opened'},preview={'text':'PRIVATE_CACHE_WORDS','mine':True,'photo':url})
            add('project-alpha','ProjectAlphaChat',800_000,folder=str(alpha),space=None);add('project-beta','ProjectBetaChat',900_000,folder=str(beta),space=None);add('hidden-alpha','HiddenAlpha',0,folder=str(alpha),space=None,archived=True)
            add('routine-one','RoutineFirst',500_000,routine=True);add('routine-two','RoutineSecond',100_000,routine=True)
            (store/'chats/home-1.json').write_text(json.dumps({'version':1,'messages':[{'role':'user','text':'Picture prompt','attachments':[{'name':'green.png','image':True}],'content':[{'type':'image_url','image_url':{'url':url}}]},{'role':'assistant','content':'# Omitted heading\n**PREVIEW_ANSWER** words'}],'tokens':2}))
            index={'version':1,'chats':chats,'folders':[{'path':str(beta),'name':'BetaProject','collapsed':True,'added':0},{'path':str(alpha),'name':'AlphaProject','collapsed':True,'added':0},{'path':str(empty),'name':'EmptyProject','collapsed':True,'added':0}],'home':{'collapsed':False},'unknown':'keep'};(store/'index.json').write_text(json.dumps(index));(store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'ghost','nativeRoutinesCollapsed':True,'provider':'custom','model':'sidebar-fixture'}));(store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned sidebar peer','kind':'responses','base_url':f'http://127.0.0.1:{peer.server_port}/v1','model':'sidebar-fixture'}));(store/'routines.json').write_text(json.dumps({'version':1,'items':[{'id':'r-one','chat':'routine-one','text':'First task','rule':{'kind':'every','minutes':60},'own':True,'next':now+86_400_000,'created':now},{'id':'r-two','chat':'routine-two','text':'Second task','rule':{'kind':'every','minutes':60},'own':True,'next':now+172_800_000,'created':now}]}))
            report['fixture']={'index':index,'bodies':{chat['id']:state.read(store/f'chats/{chat["id"]}.json') for chat in chats},'routines':state.read(store/'routines.json')}
            f=state.Flow(ui,report,'sidebar').start('empty',profile)
            try:
                controls.click_word(f,'HomeOne');f.expect_text('PREVIEW_ANSWER','Home row opens its original conversation')
                state.wait(lambda:next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='home-1').get('preview',{}).get('text')=='PREVIEW_ANSWER words','Initial native preview fill did not read original Markdown')
                words=f.ocr('initial');f.check('Protected cached index words never enter the sidebar','PRIVATE_CACHE_WORDS' not in words);f.check('Home shows five root families before Show all','HomeFive' in words and 'HomeSix' not in words and 'ChildSix' not in words);f.shot('home-preview-and-folded-projects')
                preview=next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='home-1')['preview'];state.wait(lambda:next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='home-1')['preview'].get('photo','').startswith('data:image/jpeg;base64,'),'Data preview was not cropped and cached as JPEG')
                preview=next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='home-1')['preview'];thumb=ui.temporary/'thumb.jpg';thumb.write_bytes(base64.b64decode(preview['photo'].split(',',1)[1]));f.check('User image preview is cached as a source-sized112px square',Image.open(thumb).size==(112,112) and preview['mine'] is False)
                scroll(f);controls.click_word(f,'all');controls.click_word(f,'HomeSix');controls.click_word(f,'less');f.expect_text('ChildSix','Show less keeps the active late root with its whole fork family');f.shot('active-late-family');f.check('Active family survives trimming without changing stored ancestry',next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='home-child')['fork']=='home-6')
                search(f,'ChildSix');f.expect_text('ChildSix','Search temporarily expands and exposes matching Home descendants');f.shot('search-descendant');search(f,'');scroll(f,False,30);controls.click_word(f,'Chats');state.wait(lambda:state.read(store/'index.json')['home']['collapsed'],'Home collapse did not persist');f.check('Home collapse hides rows from interaction','HomeOne' not in f.ocr('home-collapsed'))
                _,routines_y=left_point(f,'Routines');f.click(100,routines_y);f.expect_text('RoutineFirst','Routine section expands its scheduled conversations');f.check('Routine section sorts by next due time rather than updated time',left_point(f,'RoutineFirst')[1]<left_point(f,'RoutineSecond')[1]);f.click(100,routines_y)
                scroll(f);_,alpha_y=left_point(f,'AlphaProject');_,beta_y=left_point(f,'BetaProject');f.check('Project ordering includes activity from archived chats',alpha_y<beta_y);f.click(100,alpha_y);f.expect_text('ProjectAlphaChat','Project collapse expands its own conversation rows');scroll(f,False,30);_,routine_y=left_point(f,'Routines');f.click(100,routine_y);f.shot('expanded-project-and-routines');f.click(100,routine_y);_,alpha_y=left_point(f,'AlphaProject');f.click(100,alpha_y)
                _,empty_y=left_point(f,'EmptyProject');f.click(210,empty_y);time.sleep(3.2);f.click(210,empty_y);f.check('Expired delete confirmation rearms without deleting the project',any(folder['path']==str(empty) for folder in state.read(store/'index.json')['folders']));f.click(210,empty_y);state.wait(lambda:not any(folder['path']==str(empty) for folder in state.read(store/'index.json')['folders']),'Confirmed project removal did not commit');f.check('Deleting a project group never removes actual project files',(empty/'keep.txt').read_text()=='Actual project bytes stay untouched')
                f.close();f.start('empty',profile);f.check('Home, project and routine folds survive an actual restart',state.read(store/'index.json')['home']['collapsed'] and next(folder for folder in state.read(store/'index.json')['folders'] if folder['path']==str(alpha))['collapsed'] and state.read(store/'native-preferences.json')['nativeRoutinesCollapsed'])
                scroll(f,False,30);_,routine_y=left_point(f,'Routines');before=len(state.read(store/'index.json')['chats']);f.click(210,routine_y);f.expect_text('Task','Routine plus opens its dedicated creation form');f.text('CANCELLED_SIDEBAR_TASK');controls.click_word(f,'Cancel',min_x=300);f.check('Cancelling a new routine publishes neither chat nor schedule',len(state.read(store/'index.json')['chats'])==before and len(state.read(store/'routines.json')['items'])==2)
                _,routine_y=left_point(f,'Routines');f.click(210,routine_y);f.text('OWNED_SIDEBAR_TASK');_,time_y=controls.word_point(f,'Local',min_x=240);f.replace(600,time_y+40,(datetime.now()+timedelta(hours=12)).strftime('%H:%M'));controls.click_word(f,'Save',min_x=240)
                state.wait(lambda:len(state.read(store/'index.json')['chats'])==before+1,'Routine creation did not publish its dedicated chat');created=state.read(store/'index.json')['chats'][-1];item=next(item for item in state.read(store/'routines.json')['items'] if item['chat']==created['id']);f.check('Routine plus creates a private Scoria-kind chat with its saved model and own schedule',created['routine'] and isinstance(created['space'],str) and created.get('kind')!='chat' and created['model']=='sidebar-fixture' and item['own'] and item['text']=='OWNED_SIDEBAR_TASK');f.shot('created-own-routine')
                controls.click_word(f,'Chats',max_x=240);controls.click_word(f,'HomeOne',max_x=240);start=controls.word_point(f,'HomeTwo',max_x=240);body_before=state.read(store/'chats/home-2.json');state.capture.run(['xdotool','mousemove','--window',f.window,str(start[0]),str(start[1]),'mousedown','1','mousemove','--window',f.window,str(start[0]+35),str(start[1]),'sleep','.2','mousemove','--window',f.window,'1000','400','sleep','.5','mouseup','1'],ui.env)
                f.expect_text('USER_ONLY_WORDS','Dragging an inactive sidebar row opens its saved conversation in the second pane');report['right_pane_word_point']=controls.word_point(f,'USER_ONLY_WORDS',min_x=760);words=f.ocr('split-drop');f.check('Sidebar drop retains the original pane and never mutates the dropped history','PREVIEW_ANSWER' in words and words.count('Notes')>=2 and state.read(store/'chats/home-2.json')==body_before);f.shot('split-drop-opened')
                f.check('Browsing previews, folds and projects makes no provider request',not workspace.Peer.requests)
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:workspace.Peer.gate.set();peer.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
