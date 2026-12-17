#!/usr/bin/env python3
"""Live in-page photo modal, source geometry and opt-in HTTP previews on private Xvfb."""
import contextlib
import importlib.util
import json
import tempfile
import threading
import time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('photo_test',Path(__file__).with_name('smoke-native-photo.py'))
photo=importlib.util.module_from_spec(spec);spec.loader.exec_module(photo)
state=photo.state

def main():
    output=ROOT/'rust/visual/native/main-photo-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};requests=[]
    class Peer(BaseHTTPRequestHandler):
        def log_message(self,*args):pass
        def do_GET(self):
            requests.append(self.path)
            data=(ROOT/'rust/visual/photo-fixtures/photo-one.png').read_bytes()
            self.send_response(200);self.send_header('Content-Type','image/png');self.end_headers();self.wfile.write(data)
    server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix='scoria-main-photo-binary-') as pinned,state.capture.NativeCapture(photo.pinned_binary(pinned),output,software=True) as ui,contextlib.ExitStack() as cleanup:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'main-photo-profile';store=profile/'store';store.mkdir(parents=True)
            for file,value in [('awake',{'on':False,'lid':False}),('notify',{'on':False}),('quick',{'on':False})]: (profile/(file+'.json')).write_text(json.dumps(value))
            f=state.Flow(ui,report,'main-photo').start('empty',profile)
            def popup():
                return state.capture.run(['xdotool','search','--onlyvisible','--name','^Scoria Photo$'],ui.env,check=False).returncode==0
            def pixels(color):
                with Image.open(output/f.shot('pixels-'+color)).convert('RGB') as image:
                    mask=image.point(lambda _:0).convert('L')
                    mask.putdata([255 if ((color=='red' and 195<r<240 and 20<g<65 and 10<b<55) or (color=='blue' and 180<b<230 and 10<r<45 and 40<g<85)) else 0 for r,g,b in image.get_flattened_data()])
                    return mask.getbbox()
            def click_color(color):
                box=[None];state.wait(lambda:bool(box.__setitem__(0,pixels(color)) or box[0]),'Missing '+color+' preview')
                b=box[0];report.setdefault('click_bounds',[]).append({'color':color,'box':b});print('click',color,b,flush=True);f.click((b[0]+b[2])//2,(b[1]+b[3])//2)
            def geometry(color,expected,label):
                state.wait(lambda:pixels(color) is not None,label)
                box=pixels(color);actual=(box[2]-box[0],box[3]-box[1]);f.check(label,all(abs(a-b)<=2 for a,b in zip(actual,expected)),{'actual':actual,'expected':expected,'bbox':box})
            try:
                dropper=photo.quick.attachments.Smoke(ui,report);dropper.window=f.window;cleanup.callback(dropper.cleanup);dropper.start_drag_source()
                dropper.drop([ROOT/'rust/visual/photo-fixtures/photo-one.png',ROOT/'rust/visual/photo-fixtures/photo-two.png'],x=650,y=500)
                f.expect_text('photo-one.png','Main attachments accept physical file drop')
                click_color('red');geometry('red',(240,160),'Main thumbnail opens a working in-page viewer')
                f.check('Main photo uses its existing OS window',not popup())
                geometry('red',(240,160),'Small photo scales up to the original2.5 cap');f.shot('first-small')
                f.keys('Right');f.expect_text('photo-two.png','Right navigates the in-page stack')
                geometry('blue',(1196,673),'Large photo reaches the original main viewport bounds');f.shot('second-large')
                f.click(640,400);geometry('blue',(1196,673),'A press on the image retains the modal')
                state.capture.run(['xdotool','windowsize',f.window,'960','640'],ui.env);ui.expected_size=(960,640);time.sleep(.5)
                geometry('blue',(876,493),'Resizing recomputes the live in-page layout');f.shot('resized')
                f.keys('Home');geometry('red',(240,160),'Home returns to the first photo')
                f.keys('Left');geometry('red',(240,160),'Left preserves the first-photo boundary')
                f.keys('Escape');f.check('Escape restores the draft without a child window',not popup() and f.process.poll() is None)
                state.wait(lambda:pixels('red') is not None and pixels('red')[2]-pixels('red')[0]<150,'Escape left the old modal pixels visible')
                f.keys('Return');geometry('red',(240,160),'Closing restores the thumbnail opener focus for keyboard reopening');f.keys('Escape')
                click_color('red');f.click(15,150);time.sleep(.3)
                box=pixels('red');f.check('Backdrop press closes the in-page viewer',box is not None and box[2]-box[0]<150)
                f.close()
                # Assistant Markdown URLs are visible as a network decision before any request occurs.
                (store/'chats').mkdir(exist_ok=True);chat=store/'chats/photo-consent.json';url=f'http://127.0.0.1:{server.server_port}/held-photo.png'
                chat.write_text(json.dumps({'version':1,'messages':[{'role':'assistant','content':f'[![]({url})](https://www.example.com/photo-source)'}]}))
                (store/'index.json').write_text(json.dumps({'version':1,'folders':[],'chats':[{'id':'photo-consent','title':'Photo source','folder':'','created':0,'updated':0}]}))
                ui.expected_size=(1280,840);f=state.Flow(ui,report,'main-photo-consent').start('empty',profile);f.click(100,260);time.sleep(1)
                f.expect_text('Load photo from','Unknown image origins display an explicit load decision')
                f.check('An untrusted Markdown image makes no automatic network request',requests==[])
                state.capture.run(['xdotool','windowsize',f.window,'960','640'],ui.env);ui.expected_size=(960,640);time.sleep(.3)
                f.click(600,230);geometry('red',(240,160),'Explicit click loads the selected remote photo')
                state.wait(lambda:len(requests)>0,'Explicit image consent made no request')
                f.check('Only the selected image request is authorized',set(requests)=={'/held-photo.png'})
                f.shot('source-link');f.expect_text('example','The source link is retained in the main photo footer')
                f.keys('Escape');f.check('Closing remote media retains the main conversation',f.process.poll() is None and not popup())
            finally:f.close()
    except BaseException as error: report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
