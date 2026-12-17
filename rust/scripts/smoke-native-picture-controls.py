#!/usr/bin/env python3
"""Source-sized picture radios, real private file picker and removal controls."""
import importlib.util,json,time
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('picture_attachments',Path(__file__).with_name('smoke-native-attachments.py'))
a=importlib.util.module_from_spec(spec);spec.loader.exec_module(a)

def read(path,default=None):
    try:return json.loads(path.read_text())
    except FileNotFoundError:return default

def main():
    output=ROOT/'rust/visual/native/picture-controls-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with a.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256;f=a.Smoke(ui,report)
            try:
                f.isolate_portals();profile=ui.temporary/'profile';store=profile/'store';store.mkdir(parents=True)
                (store/'native-preferences.json').write_text('{"theme":"basalt"}')
                for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
                picture=ui.temporary/'owned-red.png';Image.new('RGB',(160,100),'#ff2020').save(picture)
                f.process,f.window,f.log,_=ui.open('basalt','settings-appearance',profile);time.sleep(1)
                f.shot('picture-initial')
                f.click(521,680);f.picker(picture,open_picker=False)
                index=store/'backdrops/index.json';picks=store/'backdrops/picks.json'
                a.wait(lambda:bool(read(index,{}).get('items')),'Real picture picker did not add an item')
                item=read(index)['items'][0];id=item['id']
                a.wait(lambda:read(picks,{}).get('dark')==id,'Added picture was not selected')
                f.check('Real private file picker caches the picture and source square thumbnail',item['width']==160 and item['height']==100 and item['thumb'].startswith('data:image/webp;base64,') and read(store/f'backdrops/{id}.json')['data'].startswith('data:image/webp;base64,'))
                time.sleep(.4);f.shot('picture-added')
                f.key('Escape');f.shot('picture-chat-background')
                f.close();f.process,f.window,f.log,_=ui.open(None,'settings-appearance',profile);time.sleep(.5)
                f.check('Picture selection restores after restart',read(picks)['dark']==id)
                f.shot('picture-restarted')
                f.click(797,240)
                f.check('Light selection starts independent of Dark',not read(picks,{}).get('light'))
                f.click(473,680);f.key('Right')
                a.wait(lambda:read(picks,{}).get('light')==id,'Right arrow did not select the picture')
                f.check('Right arrow selects the next picture tile',True)
                f.key('Down');a.wait(lambda:not read(picks,{}).get('light'),'Down did not wrap to No picture')
                f.check('Down arrow wraps to No picture',True)
                f.key('Up');a.wait(lambda:read(picks,{}).get('light')==id,'Up did not wrap to picture')
                f.key('Home','End');f.check('Home and End retain the source picture selection',read(picks)['light']==id)
                f.check('Keyboard Light changes preserve Dark selection',read(picks)['dark']==id)
                time.sleep(.3);f.shot('picture-keyboard-selected')
                f.click(538,656)
                a.wait(lambda:not read(index,{}).get('items'),'Corner remove did not delete the picture')
                f.check('Corner Remove clears both theme picks and cached payload',not read(picks,{}).get('dark') and not read(picks,{}).get('light') and not(store/f'backdrops/{id}.json').exists())
                f.shot('picture-removed')
            finally:f.cleanup()
            frames=[ui.capture(theme,'settings-appearance') for theme in ['basalt','dark','light']]
            report['frames']=frames
            (output/'capture-report.json').write_text(json.dumps({'source':'real GPUI native X11 window','binary_sha256':ui.binary_sha256,'captures':frames,'missing':[]},indent=2)+'\n')
            report['limits']='Private software X11 and GTK picker. Source arrow behavior is also compared directly. Motion, exact focus-visible rings, temporary status-message animation and non-Linux GUI remain open.'
    except Exception as error:report['error']=str(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
