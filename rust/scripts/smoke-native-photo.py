#!/usr/bin/env python3
"""Actual Quick/main photo windows on private Xvfb, private bus and owned loopback model."""
import contextlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from PIL import Image,ImageDraw

ROOT=Path(__file__).resolve().parents[2]
def module(name,file):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(file));value=importlib.util.module_from_spec(spec);spec.loader.exec_module(value);return value
quick=module('photo_quick','smoke-native-quick.py');state=quick.state
controls=module('photo_controls','smoke-native-controls.py')

def pinned_binary(directory):
    destination=Path(directory)/'scoria'
    shutil.copy2(Path(os.environ.get('SCORIA_PHOTO_BINARY',ROOT/'rust/app/target/debug/scoria')),destination)
    return destination

def main():
    output=ROOT/'rust/visual/native/photo-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),quick.Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix='scoria-photo-binary-') as pinned,state.capture.NativeCapture(pinned_binary(pinned),output,software=True) as ui,contextlib.ExitStack() as cleanup:
            report['binary_sha256']=ui.binary_sha256
            bus=subprocess.Popen(['dbus-daemon','--session','--nofork','--print-address=1'],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=ui.env)
            cleanup.callback(lambda:(bus.terminate(),bus.wait(timeout=3)) if bus.poll() is None else None)
            ui.env['DBUS_SESSION_BUS_ADDRESS']=bus.stdout.readline().strip()
            profile=ui.temporary/'photo-profile';store=profile/'store';(store/'providers').mkdir(parents=True)
            (profile/'awake.json').write_text(json.dumps({'on':False,'lid':False}));(profile/'notify.json').write_text(json.dumps({'on':False,'sound':False}))
            (profile/'quick.json').write_text(json.dumps({'on':True,'shortcut':'Ctrl+Alt+Q'}))
            (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'photo-fixture','mode':'ask'}))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned photo peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'photo-fixture'}))
            f=state.Flow(ui,report,'photo').start('empty',profile);main_window=f.window
            def find(title,visible=True):
                result=state.capture.run(['xdotool','search','--all',*(['--onlyvisible'] if visible else []),'--pid',str(f.process.pid),'--name','^'+title+'$'],ui.env,check=False)
                return result.stdout.strip().splitlines()[-1] if result.returncode==0 and result.stdout.strip() else None
            def photo():return find('Scoria Photo')
            def expect_photo(text,label):
                state.wait(lambda:''.join(text.casefold().split()) in ''.join(f.ocr().casefold().split()),label,timeout=15)
                f.check(label,True)
            def focus_photo():
                try:state.wait(lambda:bool(photo()),'Actual native photo popup did not appear',timeout=10)
                except BaseException:
                    f.shot('missing-photo');report['missing_photo_text']=f.ocr('missing-photo-ocr');report['window_tree']=state.capture.run(['xwininfo','-root','-tree'],ui.env).stdout
                    other=state.capture.run(['xdotool','search','--name','^Scoria Photo$'],ui.env,check=False).stdout.strip().splitlines()
                    if other:report['photo_stats']=state.capture.run(['xwininfo','-id',other[-1]],ui.env).stdout;report['photo_props']=state.capture.run(['xprop','-id',other[-1],'_NET_WM_PID'],ui.env).stdout
                    raise
                f.window=photo()
                reply=state.capture.run(['xdotool','getwindowgeometry','--shell',f.window],ui.env).stdout
                bounds={k:int(v) for k,v in (line.split('=') for line in reply.splitlines()) if k in ['X','Y','WIDTH','HEIGHT']}
                ui.expected_size=(bounds['WIDTH'],bounds['HEIGHT'])
                state.capture.run(['xdotool','windowmove',f.window,'0','0','windowfocus','--sync',f.window],ui.env);time.sleep(.3);return bounds
            def color_center(color,minimum=100):
                file=output/f.shot('color-'+color)
                with Image.open(file).convert('RGB') as image:
                    points=[]
                    for y in range(image.height):
                        for x in range(image.width):
                            r,g,b=image.getpixel((x,y))
                            if (color=='red' and r>180 and g<90 and b<90) or (color=='blue' and b>160 and r<80 and g<110) or (color=='green' and g>140 and r<60 and b<120):points.append((x,y))
                    if len(points)<minimum:return None
                    return (sum(x for x,_ in points)//len(points),sum(y for _,y in points)//len(points))
            def click_color(color):
                point=[None]
                state.wait(lambda:bool(point.__setitem__(0,color_center(color)) or point[0]),'Native image pixels not visible: '+color)
                f.click(*point[0])
            try:
                time.sleep(.7);f.keys('ctrl+alt+q');state.wait(lambda:bool(find('Scoria Quick Chat')),'Quick did not open')
                quick_window=find('Scoria Quick Chat');f.window=quick_window;ui.expected_size=(380,540)
                state.capture.run(['xdotool','windowmove',f.window,'0','0','windowfocus','--sync',f.window],ui.env);time.sleep(.4)
                files=[]
                for name,size,color in [('photo-one.png',(96,64),'#dc281e'),('photo-two.png',(640,360),'#183ad2')]:
                    path=ui.temporary/name;image=Image.new('RGB',size,color);ImageDraw.Draw(image).text((8,8),name,fill='white');image.save(path);files.append(path)
                    fixture_dir=ROOT/'rust/visual/photo-fixtures';fixture_dir.mkdir(parents=True,exist_ok=True);image.save(fixture_dir/name)
                dropper=quick.attachments.Smoke(ui,report);dropper.window=f.window;cleanup.callback(dropper.cleanup);dropper.start_drag_source();dropper.drop(files,x=190,y=325)
                f.expect_text('photo-one.png','The Quick composer reads image attachments through physical file drop')
                click_color('red');first=focus_photo();expect_photo('photo-one.png','The thumbnail opens its real photo window with its filename')
                f.check('A small image uses the original2.5growth cap and minimum frame size',first['WIDTH']==368 and first['HEIGHT']==370)
                f.shot('first-small')
                f.keys('Right');time.sleep(.4);large=focus_photo();expect_photo('photo-two.png','Right advances the actual photo stack')
                f.check('A large image fits the original74percent screen reach',large['WIDTH']==1248 and large['HEIGHT']==840)
                f.shot('second-large');f.keys('Right');time.sleep(.2)
                f.check('The final photo does not wrap past the end','photo-two.png' in ''.join(f.ocr().split()))
                f.keys('Home');time.sleep(.3);focus_photo();expect_photo('photo-one.png','Home returns to the first photo')
                f.keys('Left');time.sleep(.2);f.check('The first photo does not wrap before the beginning','photo-one.png' in ''.join(f.ocr().split()))
                f.keys('End');time.sleep(.3);focus_photo();expect_photo('photo-two.png','End selects the final photo')
                f.keys('Escape');state.wait(lambda:not photo(),'Escape did not close the photo popup')
                f.window=quick_window;ui.expected_size=(380,540);f.check('Escape closes only the photo and retains the Quick attachment draft',find('Scoria Quick Chat') is not None and f.process.poll() is None)
                click_color('blue');focus_photo();f.keys('ctrl+alt+q')
                state.wait(lambda:not photo() and not find('Scoria Quick Chat'),'Hiding Quick did not close its photo child')
                f.check('The owned global shortcut hides Quick and its photo child together',f.process.poll() is None)
                f.window=main_window;f.keys('ctrl+alt+q');state.wait(lambda:bool(find('Scoria Quick Chat')),'Quick did not reopen after photo hide')
                f.window=find('Scoria Quick Chat');ui.expected_size=(380,540);time.sleep(.4)
                f.text('photo attachment task');f.keys('Return');f.expect_text('Quick reply completed','The draft still sends its image attachments after closing the viewer')
                chats=list((store/'chats').glob('*.json'));chat_id=chats[0].stem
                parts=quick.Peer.requests[-1]['messages'][-1]['content']
                f.check('The actual provider receives both preserved image blocks',sum(part.get('type')=='image_url' for part in parts)==2 and any('photo attachment task' in part.get('text','') for part in parts))
                click_color('red');focus_photo()
                state.capture.run(['xdotool','windowmove',main_window,'500','0','windowfocus','--sync',main_window],ui.env)
                f.window=main_window;ui.expected_size=(1280,840);f.click(100,260)
                state.wait(lambda:not photo(),'Dropping the idle Quick owner left its photo child alive')
                state.wait(lambda:not find('Scoria Photo',False),'The dropped-owner photo window was not destroyed')
                f.check('An idle Quick ownership handoff disposes its photo after the old weak owner disappears',f.process.poll() is None)
                state.capture.run(['xdotool','windowmove',main_window,'0','0'],ui.env)
                f.expect_text('photo attachment task','The main owner retains the saved conversation after disposing the Quick photo owner')
                f.close()
                # The original ogpic scheme and native password UI, using only this disposable profile.
                picture=profile/'pictures'/chat_id/'abcdef0123456789abcd.webp';picture.parent.mkdir(parents=True)
                Image.new('RGB',(480,300),'#14aa50').save(picture,'WEBP')
                Image.open(picture).save(ROOT/'rust/visual/photo-fixtures/photo-private.webp','WEBP')
                transcript=state.read(chats[0]);transcript['messages'].append({'role':'user','nativeGeneratedImages':[{'url':f'ogpic://chat/{chat_id}/{picture.name}','label':'Protected-source-photo','width':480,'height':300}],'content':[]});chats[0].write_text(json.dumps(transcript))
                ui.expected_size=(1280,840);f=state.Flow(ui,report,'photo-private').start('empty',profile);private_main_window=f.window;f.click(100,260)
                f.expect_text('Protected-source-photo','An existing source ogpic picture renders in the native chat')
                controls.open_chat_menu(f,chat_id);controls.click_word(f,'password')
                f.check('A generic menu press never opens the photo behind that menu',photo() is None)
                f.replace(600,405,'native-photo-fixture');f.keys('Return')
                report['password_focus']=state.capture.run(['xdotool','getwindowfocus','getwindowname'],ui.env,check=False).stdout
                report['password_window']=state.capture.run(['xdotool','getwindowname',f.window],ui.env,check=False).stdout
                f.expect_text('Repeat password','The real password dialog accepts its first entry')
                f.replace(600,405,'native-photo-fixture');controls.click_word(f,'Lock',last=True)
                f.expect_text('Unlock chat','Password protection closes media and locks the active chat')
                f.check('The source picture file is sealed and no photo window remains',picture.read_bytes().startswith(b'OGPS1') and photo() is None)
                f.replace(600,435,'native-photo-fixture');f.keys('Return');f.expect_text('Protected-source-photo','The protected source media reopens only after its chat is unlocked')
                click_color('green');state.wait(lambda:color_center('green',200000) is not None,'Protected in-page viewer did not enlarge its photo')
                f.check('The protected photo opens in the main in-page viewer',True)
                f.check('The in-page viewer decrypts the owned OGPS1 picture in memory without a child window',color_center('green') is not None and picture.read_bytes().startswith(b'OGPS1') and photo() is None)
                f.shot('protected-picture')
                state.capture.run([str(ROOT/'rust/app/target/debug/examples/x11-close-request'),private_main_window],ui.env)
                state.wait(lambda:not find('Scoria GPUI'),'Closing the main owner left protected media visible')
                f.check('Closing the main window hides its in-page protected media and disposes the viewer',f.process.poll() is None and photo() is None)
                state.capture.run([str(ui.binary),'--profile',str(profile)],ui.env)
                state.wait(lambda:bool(find('Scoria GPUI')),'Second-instance activation did not restore the hidden main owner')
                state.wait(lambda:state.capture.run(['xdotool','getwindowfocus'],ui.env).stdout.strip()==private_main_window,'Second-instance activation did not focus the restored main owner')
                f.check('Restoring the hidden main owner retains its protected chat after photo disposal',f.process.poll() is None)
                f.window=private_main_window;ui.expected_size=(1280,840)
                f.keys('ctrl+n');f.click(100,260);f.expect_text('Unlock chat','Leaving the protected media owner releases its unlock key')
                f.check('Locked media paints no previous image pixels and leaves ciphertext on disk',color_center('green') is None and picture.read_bytes().startswith(b'OGPS1') and photo() is None)
                f.shot('locked-no-media')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
