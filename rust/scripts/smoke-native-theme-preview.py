#!/usr/bin/env python3
"""Private desktop checks for the Appearance theme radio group."""
import importlib.util,json
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('theme_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)

def main():
    output=ROOT/'rust/visual/native/theme-preview-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'theme-profile';store=profile/'store';store.mkdir(parents=True)
            prefs=store/'native-preferences.json';prefs.write_text(json.dumps({'theme':'basalt','themeMarker':{'preserve':True}}))
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            flow=state.Flow(ui,report,'theme-preview').start('settings-appearance',profile)
            try:
                flow.expect_text('System','All four source theme choices are visible')
                flow.shot('initial')
                flow.click(515,240)
                for key,choice in [('Right','dark'),('Down','light'),('Right','system'),('Down','basalt'),('Left','system'),('Up','light')]:
                    flow.keys(key)
                    state.wait(lambda:state.read(prefs).get('theme')==choice,'Theme arrow selection did not match source: '+key+' '+choice)
                    flow.check('Arrow '+key+' selects '+choice+' and wraps as source',True)
                flow.keys('Home','End')
                flow.check('Home and End preserve the source selection',state.read(prefs)['theme']=='light')
                flow.check('Theme updates preserve unrelated preferences',state.read(prefs)['themeMarker']=={'preserve':True})
                flow.shot('keyboard-light')
                flow.close();flow=state.Flow(ui,report,'theme-preview')
                flow.process,flow.window,flow.log,flow.profile=ui.open(None,'settings-appearance',profile)
                flow.expect_text('On the light theme','Restart restores the selected light theme in the UI')
                flow.check('Selected theme survives process restart',state.read(prefs)['theme']=='light')
                flow.shot('before-bubble')
                flow.click(787,410)
                flow.shot('after-bubble-click')
                state.wait(lambda:state.read(prefs).get('look',{}).get('light',{}).get('bubble')=='pine','Bubble swatch did not persist')
                flow.expect_text('Pine','Custom bubble selection is rendered after saving')
                flow.check('Current bubble choice updates the theme-preview inputs',True)
                flow.shot('custom-bubble')
                index=store/'index.json'
                flow.check('Theme keyboard and preview actions do not create a chat',not index.exists() or not state.read(index).get('chats'))
            finally:flow.close()
            frames=[ui.capture(theme,'settings-appearance') for theme in ['basalt','dark','light']]
            report['frames']=frames
            (output/'capture-report.json').write_text(json.dumps({'source':'real GPUI native X11 window','binary_sha256':ui.binary_sha256,'captures':frames,'missing':[]},indent=2)+'\n')
            report['limits']='Private software X11; reference color/arrow helpers and three screenshot pairs are separate. OS theme change notifications, transition animation and hardware DPI remain broader parity work.'
    except Exception as error:
        report['error']=str(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
