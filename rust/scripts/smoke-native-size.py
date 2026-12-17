#!/usr/bin/env python3
"""Real Size controls and geometry on owned software X11 displays/profiles."""
import importlib.util,json,os,re,subprocess,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('size_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)

class Capture(state.capture.NativeCapture):
    display_size=os.environ.get('SCORIA_SIZE_SCREEN','1600x1000x24')
    window_size=None if '--fit' in os.sys.argv else (1280,840)
    def geometry(self,window):
        value=state.capture.run(['xdotool','getwindowgeometry','--shell',window],self.env).stdout
        return {key:int(value) for key,value in re.findall(r'^(X|Y|WIDTH|HEIGHT)=(-?\d+)$',value,re.M)}
    def shot(self,window,name):
        bounds=self.geometry(window);self.expected_size=(bounds['WIDTH'],bounds['HEIGHT'])
        return super().shot(window,name)

def main():
    suffix='-fit-'+Capture.display_size if '--fit' in os.sys.argv else ''
    output=ROOT/('rust/visual/native/size-smoke'+suffix);output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with Capture(Path(os.environ.get('SCORIA_SIZE_BINARY','/tmp/scoria-size-pin/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'size-profile';profile.mkdir()
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            flow=state.Flow(ui,report,'size').start('settings-appearance',profile)
            def scroll(count=18):
                state.capture.run(['xdotool','mousemove','--window',flow.window,'850','650','click','--repeat',str(count),'--delay','15','5'],ui.env)
                time.sleep(.4)
            def minimum():
                text=state.capture.run(['xprop','-id',flow.window,'WM_NORMAL_HINTS'],ui.env).stdout
                found=re.search(r'minimum size:\s*(\d+) by (\d+)',text)
                return tuple(map(int,found.groups())) if found else None
            try:
                if '--fit' in os.sys.argv:
                    width,height,_=map(int,Capture.display_size.split('x'))
                    zoom=round(min(2.5,max(1,min(width/1920,height/1080)))/.05)*.05
                    bounds=ui.geometry(flow.window)
                    expected=(min(round(1280*zoom),round(width*.92)),min(round(840*zoom),round(height*.92)))
                    flow.check('Auto fit opens actual window at source dimensions', (bounds['WIDTH'],bounds['HEIGHT'])==expected,{'zoom':zoom,'bounds':bounds,'expected':expected})
                    flow.check('Auto fit installs display-capped native minima',minimum()==(min(round(500*zoom),round(width*.92)),min(round(540*zoom),round(height*.9))),minimum())
                    scroll();flow.shot('auto-fit')
                    if zoom>1:
                        state.capture.run(['xprop','-root','-f','_NET_WORKAREA','32c','-set','_NET_WORKAREA',f'0, 0, {width}, {height//2}'],ui.env)
                        fitted=round(min(2.5,max(1,min(width/1920,(height//2)/1080)))/.05)*.05
                        wanted=(min(round(500*fitted),round(width*.92)),min(round(540*fitted),round(height*.45)))
                        state.wait(lambda:minimum()==wanted,'Auto did not observe private work-area change')
                        flow.check('Auto refits to actual X11 work area instead of full screen',True,{'zoom':fitted,'minimum':minimum()})
                        flow.check('Automatic display changes do not write a manual choice',not (profile/'size.json').exists())
                        state.capture.run(['xprop','-root','-remove','_NET_WORKAREA'],ui.env)
                        state.wait(lambda:minimum()==(min(round(500*zoom),round(width*.92)),min(round(540*zoom),round(height*.9))),'Auto did not recover the full private work area')
                        flow.check('Auto restores after the private work-area reservation is removed',True)
                        flow.shot('work-area-restored')
                    return
                scroll();flow.shot('initial-controls')
                if '--probe' in os.sys.argv:return
                size=profile/'size.json'
                def selected(choice):
                    state.wait(lambda:state.read(size,{}).get('choice')==choice,'Size choice did not persist '+str(choice))
                    flow.check('Real size action persists '+str(choice),True)
                    time.sleep(.5)
                # Coordinates are observed from the captured100%/125% controls,
                # on this owned1280x840 window; no synthetic model actions.
                flow.click(981,388);selected(1.1)
                flow.keys('ctrl+equal');selected(1.25)
                scroll();flow.shot('125-controls')
                flow.click(948,373);selected(1.1)
                flow.keys('ctrl+equal');selected(1.25);scroll()
                flow.click(850,373);selected('auto')
                flow.keys('ctrl+minus');selected(.9)
                flow.keys('ctrl+minus');selected(.8)
                scroll();flow.shot('80-controls')
                flow.keys('ctrl+minus');flow.check('Minimum size shortcut cannot go below80%',state.read(size)['choice']==.8)
                flow.close()
                flow=state.Flow(ui,report,'size').start('settings-appearance',profile)
                scroll();flow.check('Saved80% size restores native400x432 hints after restart',minimum()==(400,432),minimum())
                flow.shot('80-restored')
                flow.keys('ctrl+0');selected('auto')
                flow.shot('reset-auto')
                for choice in [1.1,1.25,1.5,1.75,2.]:flow.keys('ctrl+equal');selected(choice)
                scroll();flow.shot('200-controls')
                bounds=ui.geometry(flow.window)
                flow.check('200% uses actual display-capped1000x900 minimum',bounds['WIDTH']>=1000 and bounds['HEIGHT']>=900,bounds)
                state.capture.run(['xdotool','windowsize',flow.window,'700','500'],ui.env)
                state.wait(lambda:ui.geometry(flow.window)['WIDTH']>=1000 and ui.geometry(flow.window)['HEIGHT']>=900,'Scaled native minimum was not enforced')
                flow.check('External resize cannot leave the200% app below its minimum',True)
                flow.keys('ctrl+0');selected('auto')
            finally:flow.close()
    except Exception as error:report['error']=str(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
