#!/usr/bin/env python3
"""Physical settings locale changes and effort selection through Responses transport."""
import csv
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image,ImageOps

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('native_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)

class Peer(BaseHTTPRequestHandler):
    requests=[]
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
        events=[{'type':'response.output_text.delta','item_id':'fixture','delta':'Selected effort reached Responses'},{'type':'response.completed','response':{'usage':{'input_tokens':1,'output_tokens':1,'total_tokens':2}}}]
        reply=''.join('data: '+json.dumps(event)+'\n\n' for event in events).encode()
        self.send_response(200);self.send_header('Content-Type','text/event-stream');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)

def word_point(flow,text,last=False,min_x=0,max_x=None,ordinal=0):
    screenshot=flow.ui.output/flow.shot('find-'+text)
    observed=flow.ui.temporary/'ocr-controls.png'
    with Image.open(screenshot) as image:ImageOps.invert(image.convert('L')).point(lambda p:255 if p>170 else 0).save(observed)
    words=[]
    for path,mode in [(screenshot,'11'),(observed,'6'),(observed,'11')]:
        tsv=subprocess.run(['tesseract',str(path),'stdout','--psm',mode,'tsv'],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout
        words.extend(csv.DictReader(io.StringIO(tsv),delimiter='\t',quoting=csv.QUOTE_NONE))
        matches=[word for word in words if word['text'].strip().strip('.,:;!?').casefold()==text.casefold().strip('.,:;!?') and int(word['left'])>=min_x and (max_x is None or int(word['left'])<max_x)]
        unique=[]
        for word in sorted(matches,key=lambda word:int(word['top'])):
            if not any(abs(int(word['top'])-int(old['top']))<5 and abs(int(word['left'])-int(old['left']))<8 for old in unique):unique.append(word)
        if len(unique)>ordinal:
            word=max(unique,key=lambda word:int(word['top'])) if last else unique[ordinal]
            point=(int(word['left'])+int(word['width'])//2,int(word['top'])+int(word['height'])//2)
            return point
    raise AssertionError(f'{text!r} is not visible: '+str([word['text'] for word in words if word['text'].strip()][:80]))

def click_word(flow,text,last=False,min_x=0,max_x=None,ordinal=0):
    point=word_point(flow,text,last,min_x,max_x,ordinal)
    flow.click(*point);return point

def open_saved_chat(flow,chat_id,ordinal=0):
    chat=next(chat for chat in state.read(flow.profile/'store/index.json')['chats'] if chat['id']==chat_id)
    if chat.get('lock'):
        # Locked rows show a blurred veiled title and aria/tooltip "Locked chat";
        # OCR cannot read the title, so anchor on its folder group or Chats header
        # and use the fixed 50px row pitch.
        anchor=(Path(chat.get('folder') or '').name,) if chat.get('folder') else ()
        for label in (*anchor,'Chats'):
            try:
                _,header_y=word_point(flow,label,max_x=360)
            except AssertionError:
                continue
            first_y=header_y+43
            if label=='Chats':
                try:
                    _,draft_y=word_point(flow,'New',max_x=240)
                    if draft_y>header_y:
                        first_y=draft_y+45
                except AssertionError:
                    pass
            point=(120,int(first_y+ordinal*50))
            flow.click(*point)
            return point
        raise AssertionError(f'No locked-row anchor for {chat_id}')
    return click_word(flow,chat['title'].split()[0],max_x=240,ordinal=ordinal)

def open_chat_menu(flow,chat_id,row_word=None):
    """Context-click the explicit fixture owner; refuse ambiguous row labels."""
    chats=state.read(flow.profile/'store/index.json')['chats']
    chat=next(chat for chat in chats if chat['id']==chat_id)
    if chat.get('lock'):
        # Unlocked protected titles exist only in the live UI. Callers supply the
        # known fixture title, never decrypt a profile to navigate a test.
        assert row_word,'A protected menu needs its known visible fixture title'
        candidates=[item for item in chats if item.get('lock')]
    else:
        row_word=row_word or chat['title'].split()[0]
        candidates=[item for item in chats if not item.get('lock') and item.get('title','').split() and item['title'].split()[0].casefold()==row_word.casefold()]
    assert len(candidates)==1 and candidates[0]['id']==chat_id,('Ambiguous fixture menu owner',chat_id,row_word,[item['id']for item in candidates])
    point=word_point(flow,row_word,max_x=240)
    state.capture.run(['xdotool','mousemove','--window',flow.window,str(point[0]),str(point[1]),'click','3'],flow.ui.env)
    time.sleep(.25)
    flow.expect_text('Pin or unpin','The real sidebar menu belongs to the explicit fixture owner')
    return point

def main():
    output=ROOT/'rust/visual/native/controls-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            f=state.Flow(ui,report,'locale').start('settings-general')
            profile=f.profile
            try:
                f.click(950,215);f.keys('Escape');f.expect_text('General','Closing the language menu preserves the settings window')
                f.click(950,215);click_word(f,'Italiano')
                state.wait(lambda:state.read(profile/'store/native-preferences.json',{}).get('language')=='it','Language did not persist')
                f.expect_text('Generali','Physical language selection translates the native settings')
                f.shot('italian-settings')
            finally:f.close()
            f=state.Flow(ui,report,'locale-restart').start('settings-general',profile)
            try:f.expect_text('Generali','Native language choice survives process restart')
            finally:f.close()
            profile=ui.temporary/'responses-profile';(profile/'store/providers').mkdir(parents=True)
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'effort-fixture','effort':'high'}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Local Responses fixture','kind':'responses','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'effort-fixture'}))
            f=state.Flow(ui,report,'effort').start('empty',profile)
            try:
                click_word(f,'high');f.click(875,736);f.keys('Escape')
                state.wait(lambda:state.read(profile/'store/native-preferences.json',{}).get('effort')=='low','Effort selection did not persist')
                f.click(650,482);f.text('Verify selected effort');f.shot('typed-request');f.keys('Return')
                state.wait(lambda:bool(Peer.requests),'Native effort turn never reached Responses')
                f.check('Selected native effort reaches the Responses reasoning options',Peer.requests[0].get('reasoning',{}).get('effort')=='low')
                state.wait(lambda:any('Selected effort reached Responses' in path.read_text() for path in (profile/'store/chats').glob('*.json')),'Responses answer was not persisted')
                index=state.read(profile/'store/index.json',{})
                f.check('The chat saves its own reasoning effort',index['chats'][0]['effort']=='low')
                f.shot('response-completed')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
