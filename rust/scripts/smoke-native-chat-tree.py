#!/usr/bin/env python3
"""Physical source-family ordering, bounded indentation and archive/trash access."""
import csv,io,json,importlib.util,subprocess,threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('tree_controls',Path(__file__).with_name('smoke-native-controls.py'));controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
class Peer(BaseHTTPRequestHandler):
    posts=[]
    def log_message(self,*_):pass
    def do_GET(self):
        data=json.dumps({'data':[{'id':'tree-fixture'}]}).encode();self.send_response(200);self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
    def do_POST(self):
        self.posts.append(self.rfile.read(int(self.headers.get('Content-Length','0'))).decode());self.send_response(400);self.end_headers()
def boxes(flow,name):
    shot=flow.ui.output/flow.shot(name);tsv=subprocess.run(['tesseract',str(shot),'stdout','--psm','11','tsv'],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout
    return {word['text'].strip().casefold():{key:int(word[key]) for key in ['left','top','width','height']} for word in csv.DictReader(io.StringIO(tsv),delimiter='\t',quoting=csv.QUOTE_NONE) if word['text'].strip() and int(word['left'])<240}
def search(flow,text):
    flow.keys('ctrl+k');_,top=controls.word_point(flow,'Search',min_x=300);flow.click(600,top+50);flow.keys('ctrl+a');flow.keys('BackSpace')
    if text:flow.text(text)
    flow.keys('Escape')
def main():
    output=ROOT/'rust/visual/native/chat-tree-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};peer=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=peer.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'tree-profile';store=profile/'store';(store/'chats').mkdir(parents=True);(store/'providers').mkdir()
            fixture=state.read(ROOT/'rust/visual/chat-tree-fixtures.json')
            for chat in fixture['chats']:chat.update({'kind':'chat','space':'tree-space','folder':str(ui.temporary/'tree-home'),'named':True,'model':'tree-fixture','nativeProvider':'custom','created':0});(store/f'chats/{chat["id"]}.json').write_text(json.dumps({'version':1,'messages':[{'role':'user','text':'Tree fixture','content':'Tree fixture'}],'tokens':1}))
            (store/'index.json').write_text(json.dumps(fixture));(store/'native-preferences.json').write_text(json.dumps({'nativeWorkspaceMode':'chat','provider':'custom','model':'tree-fixture'}));(store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Tree peer','kind':'responses','base_url':f'http://127.0.0.1:{peer.server_port}/v1','model':'tree-fixture'}))
            f=state.Flow(ui,report,'chat-tree').start('empty',profile)
            try:
                controls.click_word(f,'Pinnedroot');f.expect_text('Fork from here','Tree row opens its saved conversation controls');observed=boxes(f,'family-order');report['initial_boxes']=observed
                order=[name.casefold() for name in ['Pinnedroot','Pinnedfork','Crosspin','Ancestor','Branch','Grand','Deep','Sibling','Separate','Orphan']]
                f.check('Pinned and newest-descendant families follow actual source preorder',all(name in observed for name in order) and [observed[name]['top'] for name in order]==sorted(observed[name]['top'] for name in order))
                left=lambda name:observed[name.casefold()]['left'];f.check('Fork indentation follows two source steps and clamps deeper descendants',abs(left('Pinnedfork')-left('Pinnedroot')-16)<=2 and abs(left('Branch')-left('Ancestor')-16)<=2 and abs(left('Grand')-left('Ancestor')-32)<=2 and abs(left('Deep')-left('Grand'))<=2)
                f.check('Cross-pinned and missing-parent forks stay at root indentation',abs(left('Crosspin')-left('Ancestor'))<=2 and abs(left('Orphan')-left('Ancestor'))<=2);f.shot('source-family-tree')
                state.capture.run(['xdotool','mousemove','--window',f.window,'120','650','click','--repeat','10','--delay','50','5'],ui.env)
                observed=boxes(f,'archive-trash');report['archive_boxes']=observed
                f.check('Archive and Trash remain reachable and sort by recency regardless of pins',all(name in observed for name in ['archivenew','archiveold','trashnew','trashold']) and observed['archivenew']['top']<observed['archiveold']['top'] and observed['trashnew']['top']<observed['trashold']['top'])
                f.check('Archived and trashed branch rows are flat',abs(observed['archivenew']['left']-observed['archiveold']['left'])<=2 and abs(observed['trashnew']['left']-observed['trashold']['left'])<=2);f.shot('flat-archive-trash')
                controls.click_word(f,'ArchiveOld');f.expect_text('Fork from here','An archived fork remains openable');controls.open_chat_menu(f,'archived-old');controls.click_word(f,'Archive',last=True,min_x=300)
                state.wait(lambda:not next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='archived-old')['archived'],'Archive menu did not restore the archived branch');f.check('Unarchiving preserves the saved fork parent and conversation',next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='archived-old')['fork']=='ancestor' and state.read(store/'chats/archived-old.json')['messages'][0]['text']=='Tree fixture')
                f.keys('Escape');search(f,'Grand');found=boxes(f,'search-orphan');report['search_boxes']=found
                f.check('Search keeps a matching descendant visible as a root when its parent is filtered', 'grand' in found and 'branch' not in found and 'ancestor' not in found and abs(found['grand']['left']-report['initial_boxes']['ancestor']['left'])<=2);f.shot('filtered-orphan')
                search(f,'');state.capture.run(['xdotool','mousemove','--window',f.window,'120','650','click','--repeat','10','--delay','50','5'],ui.env);controls.click_word(f,'TrashOld');controls.open_chat_menu(f,'trashed-old');controls.click_word(f,'Restore',last=True,min_x=300)
                state.wait(lambda:not next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='trashed-old')['trashed'],'Trash restore did not preserve its saved record');f.check('Restoring trash retains pinned state, fork lineage and saved messages',next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='trashed-old')['pinned'] and next(chat for chat in state.read(store/'index.json')['chats'] if chat['id']=='trashed-old')['fork']=='ancestor' and state.read(store/'chats/trashed-old.json')['messages'][0]['text']=='Tree fixture')
                f.check('Tree navigation and archive restore make no completion request',not Peer.posts)
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:peer.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
