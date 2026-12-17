#!/usr/bin/env python3
"""Observe real animated badge rounds and inert disabled controls on an isolated native window."""
import importlib.util
import json
from pathlib import Path
import subprocess
import time
from PIL import Image,ImageOps

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('notify_preview_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)


def badge(image):
    region=image.crop((450,260,1000,445)).convert('RGB')
    mask=Image.new('L',region.size)
    pixels=region.get_flattened_data() if hasattr(region,'get_flattened_data') else region.getdata()
    mask.putdata([255 if r>180 and 60<g<110 and b<120 else 0 for r,g,b in pixels])
    bounds=mask.getbbox()
    return region.crop((bounds[0]-2,bounds[1]-2,bounds[2]+2,bounds[3]+2)) if bounds else None


def main():
    output=ROOT/'rust/visual/native/notification-preview-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'observed_counts':[]}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            f=state.Flow(ui,report,'notification-preview').start('settings-notifications')
            try:
                time.sleep(1.)
                for index in range(3):
                    path=output/f.shot(f'round-{index+1}')
                    with Image.open(path) as frame:
                        cropped=badge(frame)
                        if cropped is None:raise AssertionError('The native preview has no unread badge')
                        observation=ui.temporary/f'badge-{index}.png'
                        ImageOps.expand(ImageOps.invert(cropped.convert('L').point(lambda p:255 if p>140 else 0)),border=8,fill=255).resize((256,256),Image.Resampling.NEAREST).save(observation)
                    count=subprocess.run(['tesseract',str(observation),'stdout','--psm','8','-c','tessedit_char_whitelist=123'],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout.strip()
                    report['observed_counts'].append(count)
                    if index<2:time.sleep(4.2)
                f.check('The live preview cycles its rendered unread badge through 1, 2 and 3',report['observed_counts']==['1','2','3'])
                f.click(980,190)
                path=f.profile/'notify.json'
                state.wait(lambda:state.read(path,{}).get('on') is False,'Notifications Off did not persist')
                expected=state.read(path)
                f.click(980,489);f.click(910,489)
                f.check('Disabled sound and Listen clicks leave the stored preferences unchanged',state.read(path)==expected)
                shot=output/f.shot('off-disabled')
                with Image.open(shot) as frame:f.check('Switching notifications Off rests the preview without an unread badge',badge(frame) is None)
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
