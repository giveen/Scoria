#!/usr/bin/env python3
"""Physical source-order swatch controls, using an isolated profile and display."""
import importlib.util,json,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('look_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)

def main():
    output=ROOT/'rust/visual/native/look-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'look-profile';store=profile/'store';store.mkdir(parents=True)
            prefs=store/'native-preferences.json'
            prefs.write_text(json.dumps({'theme':'basalt','lookMarker':{'preserve':True}}))
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            flow=state.Flow(ui,report,'look').start('settings-appearance',profile)
            def selected(part,id):
                state.wait(lambda:state.read(prefs).get('look',{}).get('dark',{}).get(part)==id,'Swatch selection did not persist: '+part+' '+id)
                flow.check('Native '+part+' choice '+id+' matches source keyboard order',True)
            try:
                time.sleep(1)
                flow.shot('initial')
                flow.click(475,410);flow.keys('Right');selected('bubble','ink')
                flow.expect_text('Ink','Bubble name repaints after selection')
                flow.keys('Left');selected('bubble','stock')
                flow.keys('Left');selected('bubble','wisteria')
                flow.keys('Right');selected('bubble','stock')
                flow.keys('Home','End');selected('bubble','stock')
                flow.click(467,557);flow.keys('Right');selected('ground','ink')
                flow.expect_text('Ink','Ground name repaints after selection')
                flow.click(475,410);flow.keys('Right');selected('bubble','bone')
                flow.expect_text('Bone','Matching bubble moves after Default when ground is picked')
                flow.shot('matched-bone-ink')
                flow.check('Look changes preserve unrelated preferences',state.read(prefs)['lookMarker']=={'preserve':True})
                flow.close();flow=state.Flow(ui,report,'look')
                flow.process,flow.window,flow.log,flow.profile=ui.open(None,'settings-appearance',profile)
                flow.expect_text('Bone','Matching bubble choice restores after process restart')
                flow.expect_text('Ink','Ground choice restores after process restart')
                flow.shot('restarted')
                index=store/'index.json';flow.check('Look actions do not create a chat',not index.exists() or not state.read(index).get('chats'))
            finally:flow.close()
            frames=[ui.capture(theme,'settings-appearance') for theme in ['basalt','dark','light']]
            report['frames']=frames
            (output/'capture-report.json').write_text(json.dumps({'source':'real GPUI native X11 window','binary_sha256':ui.binary_sha256,'captures':frames,'missing':[]},indent=2)+'\n')
            report['limits']='Private software X11; exact colors, aliases, matching order and key actions also use the unchanged source oracle. Motion, cross-window preference notifications and focus-visible styling remain separate work.'
    except Exception as error:report['error']=str(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
