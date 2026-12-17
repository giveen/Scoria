#!/usr/bin/env python3
"""Real Appearance picture picker, rendering, per-theme persistence and removal."""
import importlib.util
import json
from pathlib import Path
import time
from PIL import Image

ROOT=Path(__file__).resolve().parents[2]


def module(name,filename):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(filename))
    result=importlib.util.module_from_spec(spec);spec.loader.exec_module(result);return result


a=module('backdrop_attachments','smoke-native-attachments.py')
c=module('backdrop_controls','smoke-native-controls.py')


def read(path,default=None):
    try:return json.loads(path.read_text())
    except FileNotFoundError:return default


def scroll(f,count=5):
    a.capture.run(['xdotool','mousemove','--window',f.window,'950','650','click','--repeat',str(count),'--delay','90','5'],f.ui.env)
    time.sleep(.4)


def main():
    output=ROOT/'rust/visual/native/backdrops-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with a.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256;f=a.Smoke(ui,report)
            try:
                f.isolate_portals();profile=ui.temporary/'profile';store=profile/'store';store.mkdir(parents=True)
                (store/'native-preferences.json').write_text(json.dumps({'theme':'basalt'}))
                picture=ui.temporary/'backdrop.png';Image.new('RGB',(160,100),'#ff2020').save(picture)
                f.start(profile);f.shot('before-picture')
                f.click(70,808);c.click_word(f,'Appearance');scroll(f)
                f.shot('appearance-before-add')
                c.click_word(f,'pictures');f.picker(picture,open_picker=False)
                a.wait(lambda:bool(read(store/'backdrops/index.json',{}).get('items')),'Backdrop picker did not persist a picture')
                items=read(store/'backdrops/index.json')['items'];id=items[0]['id']
                f.check('Real Appearance picker writes original-format picture and square thumbnail',items[0]['width']==160 and items[0]['height']==100 and items[0]['thumb'].startswith('data:image/webp;base64,') and read(store/f'backdrops/{id}.json')['data'].startswith('data:image/webp;base64,'))
                a.wait(lambda:read(store/'backdrops/picks.json',{}).get('dark')==id,'Last added picture was not selected')
                f.shot('appearance-picture-selected');f.key('Escape');time.sleep(.7)
                filename=f.shot('picture-visible')
                with Image.open(output/filename) as image:
                    color=image.getpixel((1200,200))[:3]
                f.check('Native chat visibly renders the selected red picture under its veil',color[0]>color[1]+35 and color[0]>color[2]+35)
                picture.unlink();f.restart(profile);time.sleep(.6)
                filename=f.shot('picture-after-restart')
                with Image.open(output/filename) as image:color=image.getpixel((1200,200))[:3]
                f.check('Picture rendering survives restart and deletion of the original file',color[0]>color[1]+35 and color[0]>color[2]+35)
                f.click(70,808);c.click_word(f,'Appearance');c.click_word(f,'Light');f.key('Escape');time.sleep(.5)
                filename=f.shot('light-unselected')
                with Image.open(output/filename) as image:color=image.getpixel((1200,200))[:3]
                f.check('A dark selection does not leak into the light theme',abs(color[0]-color[1])<20 and read(store/'backdrops/picks.json',{}).get('light','')=='')
                f.click(70,808);c.click_word(f,'Appearance');scroll(f)
                f.shot('light-picture-choices')
                # The existing thumbnail is between the None and Add controls.
                f.click(584,376)
                a.wait(lambda:read(store/'backdrops/picks.json',{}).get('light')==id,'Light picture selection did not persist')
                f.check('The same cached picture can be selected independently for light',True)
                f.click(500,394)
                a.wait(lambda:read(store/'backdrops/picks.json',{}).get('light','')=='','None selection did not persist')
                f.key('Tab');f.key('Return')
                a.wait(lambda:read(store/'backdrops/picks.json',{}).get('light')==id,'Keyboard picture selection did not persist')
                f.check('Tab and Enter select the native picture tile',True)
                f.key('Escape');f.shot('light-picture-visible')
                f.click(70,808);c.click_word(f,'Appearance');scroll(f);f.shot('before-remove')
                f.click(584,420)
                a.wait(lambda:not read(store/'backdrops/index.json',{}).get('items'),'Picture remove did not persist')
                picks=read(store/'backdrops/picks.json',{})
                f.check('Removal clears both theme picks and deletes the cached original payload',not picks.get('dark') and not picks.get('light') and not (store/f'backdrops/{id}.json').exists())
                f.key('Escape');f.shot('picture-removed')
            finally:f.cleanup()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
