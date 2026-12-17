#!/usr/bin/env python3
"""Physical shortcut conflict rollback, replacement, Off and restart on an owned X11 display."""
import importlib.util
import json
from pathlib import Path
import subprocess
import time

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('quick_settings_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

def main():
    output=ROOT/'rust/visual/native/quick-settings-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};competitor=None
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'profile';profile.mkdir()
            config=profile/'quick.json';config.write_text(json.dumps({'on':True,'shortcut':'Ctrl+Alt+Q'}))
            (profile/'awake.json').write_text(json.dumps({'on':False,'lid':False}));(profile/'notify.json').write_text(json.dumps({'on':False,'sound':False}))
            f=state.Flow(ui,report,'quick-settings').start('empty',profile)
            def visible_quick():
                result=state.capture.run(['xdotool','search','--all','--onlyvisible','--pid',str(f.process.pid),'--name','^Scoria Quick Chat$'],ui.env,check=False)
                return result.returncode==0
            def shortcut(text):
                _,y=controls.click_word(f,'Shortcut:');f.replace(700,y+33,text);controls.click_word(f,'Set')
            try:
                competitor=subprocess.Popen([str(ROOT/'rust/app/target/debug/examples/hotkey-fixture'),'Ctrl+Alt+W'],env=ui.env,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True)
                assert competitor.stdout.readline().strip()=='READY','Owned conflicting shortcut did not start'
                f.click(70,808)
                state.capture.run(['xdotool','mousemove','--window',f.window,'950','650','click','--repeat','12','--delay','30','5'],ui.env);time.sleep(.4)
                state.capture.run(['xdotool','mousemove','--window',f.window,'950','400','click','--repeat','2','--delay','30','4'],ui.env);time.sleep(.3)
                shortcut('Ctrl+Alt+W')
                f.expect_text('desktop refused','A conflicting shortcut reports the desktop refusal')
                f.check('Rejected shortcut keeps the previous saved accelerator',state.read(config)['shortcut']=='Ctrl+Alt+Q')
                f.shot('refused-rollback')
                competitor.stdin.close();competitor.wait(timeout=3)
                shortcut('Ctrl+Alt+W')
                state.wait(lambda:state.read(config)['shortcut']=='Ctrl+Alt+W','Accepted shortcut did not persist')
                f.check('A released accelerator can replace the previous global binding',True)
                f.keys('ctrl+alt+q');time.sleep(.3);f.check('The replaced accelerator no longer opens Quick',not visible_quick())
                f.keys('ctrl+alt+w');state.wait(visible_quick,'The accepted accelerator did not open Quick')
                f.check('The accepted replacement opens a real Quick window',True)
                quick=state.capture.run(['xdotool','search','--all','--onlyvisible','--pid',str(f.process.pid),'--name','^Scoria Quick Chat$'],ui.env).stdout.strip().splitlines()[-1]
                state.capture.run(['xdotool','windowfocus','--sync',quick],ui.env);f.keys('Escape');state.wait(lambda:not visible_quick(),'Quick did not hide')
                state.capture.run(['xdotool','windowfocus','--sync',f.window],ui.env)
                before=config.read_bytes();controls.click_word(f,'Record');f.expect_text('Press the keys','Shortcut recorder waits for an accelerator')
                f.text('a');f.check('A plain letter is ignored while recording a shortcut',config.read_bytes()==before)
                f.keys('Escape');f.check('Escape cancels recording without closing the app or changing quick.json',f.process.poll() is None and config.read_bytes()==before)
                controls.click_word(f,'Record');f.keys('ctrl+q')
                state.wait(lambda:state.read(config)['shortcut']=='Control+Q','Ctrl+Q was not recorded before the app Quit action')
                f.check('Recording Ctrl+Q intercepts app Quit and saves the accelerator',f.process.poll() is None)
                f.keys('ctrl+q');state.wait(visible_quick,'The recorded Ctrl+Q did not open Quick')
                f.check('The recorded accelerator opens the actual quick window',True)
                quick=state.capture.run(['xdotool','search','--all','--onlyvisible','--pid',str(f.process.pid),'--name','^Scoria Quick Chat$'],ui.env).stdout.strip().splitlines()[-1]
                state.capture.run(['xdotool','windowfocus','--sync',quick],ui.env);f.keys('Escape');state.wait(lambda:not visible_quick(),'Recorded Quick did not hide')
                state.capture.run(['xdotool','windowfocus','--sync',f.window],ui.env)
                controls.click_word(f,'Record');f.keys('ctrl+shift+j')
                state.wait(lambda:state.read(config)['shortcut']=='Control+Shift+J','Replacement recorded shortcut was not saved')
                f.check('Shortcut recording preserves the source modifier order',True)
                f.shot('recorded')
                state.capture.run(['xdotool','mousemove','--window',f.window,'950','400','click','--repeat','4','--delay','30','4'],ui.env);time.sleep(.3)
                _,label_y=controls.click_word(f,'Shortcut:');f.click(726,label_y-31)
                state.wait(lambda:state.read(config)['on'] is False,'Off did not persist')
                f.keys('ctrl+shift+j');time.sleep(.4);f.check('Quick Off releases its global shortcut',not visible_quick())
                f.shot('off')
                f.close();f.start('empty',profile);f.keys('ctrl+shift+j');time.sleep(.4)
                f.check('Quick Off survives process restart',not visible_quick() and state.read(config)['on'] is False)
                report['saved_quick']=state.read(config)
            finally:
                if competitor and competitor.poll() is None:competitor.terminate();competitor.wait(timeout=3)
                f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
