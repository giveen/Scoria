#!/usr/bin/env python3
"""Actual public scrollbar interactions on disposable owned displays/profiles."""
import hashlib, importlib.util, json, os, time
from pathlib import Path
from PIL import Image

ROOT=Path(__file__).resolve().parents[2]
def module(name,file):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(file))
    result=importlib.util.module_from_spec(spec);spec.loader.exec_module(result);return result
r=module('settings_scroll_rules','smoke-native-rules-editor.py')
clipboard=module('settings_scroll_clipboard','rules-ui-clipboard.py')
class Capture(r.cap.NativeCapture):display_size='3000x2000x24'
class Flow(r.Flow):
    zoom=1.
    def click(self,x,y):super().click(round(x*self.zoom),round(y*self.zoom))
    def drag(self,x,y,to_x,to_y):super().drag(round(x*self.zoom),round(y*self.zoom),round(to_x*self.zoom),round(to_y*self.zoom))
    def check(self,label,test):super().check('Size '+str(self.zoom)+': '+label,test)
def thumb(file,zoom):
    with Image.open(file)as raw:
        image=raw.convert('RGB');points=[]
        for y in range(round(121*zoom),round(720*zoom)):
            red,green,blue=image.getpixel((round(1014*zoom),y))
            if 95<=red<=120 and 100<=green<=125 and 105<=blue<=130:points.append(y)
        groups=[]
        for y in points:
            if not groups or y>groups[-1][-1]+1:groups.append([y])
            else:groups[-1].append(y)
        groups=[group for group in groups if len(group)>15*zoom]
        if not groups:return None
        group=max(groups,key=len);return group[0]/zoom,group[-1]/zoom
def body(file,zoom):
    with Image.open(file)as image:return hashlib.sha256(image.crop(tuple(round(v*zoom)for v in(454,180,992,680))).tobytes()).hexdigest()
def exercise(ui,report,fixture,zoom):
    rules=[{'id':'owned-scroll-'+str(i),'name':fixture['name']+' '+str(i),'on':True,'event':fixture['event'],'if':[],'then':[fixture['action']]}for i in range(fixture['count'])]
    ui.window_size=(round(1280*zoom),round(840*zoom));ui.expected_size=ui.window_size
    path=r.profile(ui,'scrollbar-'+str(zoom),rules);(path/'size.json').write_text(json.dumps({'choice':zoom}))
    f=Flow(ui,report,path);f.zoom=zoom;prefix='' if zoom==1. else 'size-'+str(zoom)+'-'
    def shot(name):
        r.cap.run(['xdotool','mousemove','--window',f.window,str(round(1050*zoom)),str(round(780*zoom))],ui.env);time.sleep(.35)
        file=ui.shot(f.window,prefix+name);report['frames'][prefix+name]=file;return ui.output/file
    try:
        initial=shot('scroll-top');start=thumb(initial,zoom)
        f.check('Scrollable settings shows a measured thumb',start is not None and start[0]<=124 and start[1]<680)
        if zoom==1.:
            def press(y):r.cap.run(['xdotool','mousemove','--window',f.window,'1014',str(y),'click','1'],ui.env)
            press(690);time.sleep(.1);press(690);time.sleep(.1);press(121);time.sleep(.6)
            rapid=shot('rapid-return');rapid_thumb=thumb(rapid,zoom)
            for _ in range(2):
                if rapid_thumb is not None and rapid_thumb[0]<=124:break
                press(121);time.sleep(.6);rapid=shot('rapid-return');rapid_thumb=thumb(rapid,zoom)
            f.check('Rapid repeated paging can be reversed back to the actual top',rapid_thumb is not None and rapid_thumb[0]<=124)
        f.click(1014,690);time.sleep(.4);paged=shot('track-paged');after=thumb(paged,zoom)
        f.check('Pressing track pages the real settings viewport',after is not None and after[0]>start[0]+20 and body(initial,zoom)!=body(paged,zoom))
        f.drag(1014,(after[0]+after[1])/2,1014,705);bottom=shot('thumb-bottom');last=thumb(bottom,zoom)
        f.check('Dragging the thumb reaches the actual bottom',last is not None and last[1]>=715 and body(bottom,zoom)!=body(paged,zoom))
        r.cap.run(['xdotool','mousemove','--window',f.window,str(round(900*zoom)),str(round(680*zoom)),'click','5'],ui.env);time.sleep(.07)
        edge_file=ui.shot(f.window,prefix+'wheel-edge');report['frames'][prefix+'wheel-edge']=edge_file;edge=thumb(ui.output/edge_file,zoom)
        time.sleep(.4);settled=shot('wheel-settled');full=thumb(settled,zoom)
        f.check('An actual wheel at the bottom produces a temporary force-based squish',edge is not None and full is not None and edge[1]-edge[0]<full[1]-full[0]-2)
        f.check('The edge squish settles without a synthetic repeating pulse',full is not None and abs(full[0]-last[0])<=1/zoom and abs(full[1]-last[1])<=1/zoom)
        f.drag(1014,(last[0]+last[1])/2,1014,0);top=shot('thumb-top');restored=thumb(top,zoom)
        f.click(520,420);f.click(726,174);f.keys('ctrl+a','ctrl+c');first=clipboard.read(ui)
        f.check('Dragging outside the track clamps and restores the real first rule',restored is not None and restored[0]<=124 and first==fixture['name']+' 0')
        f.check('Scrolling does not mutate the owned rules',f.rules()==rules)
        if zoom==1.:
            f.click(505,174);f.click(338,176);f.scroll();f.click(338,328)
            reset_frame=shot('page-reset');reset_thumb=thumb(reset_frame,zoom)
            f.click(520,420);f.click(726,174);f.keys('ctrl+a','ctrl+c')
            f.check('Changing Settings pages resets the viewport to the real first rule',reset_thumb is not None and reset_thumb[0]<=124 and clipboard.read(ui)==fixture['name']+' 0')
        report['sizes'].append({'zoom':zoom,'window':list(ui.window_size),'initial_thumb':start,'paged_thumb':after,'bottom_thumb':last,'edge_thumb':edge,'restored_thumb':restored})
    finally:f.close()
    path=r.profile(ui,'fitting-'+str(zoom),[]);(path/'size.json').write_text(json.dumps({'choice':zoom}))
    f=Flow(ui,report,path);f.zoom=zoom
    try:
        fitting=shot('fitting-page')
        f.check('A fitting page has no fake scrollbar or edge-compression indicator',thumb(fitting,zoom)is None and f.rules()==[])
    finally:f.close()
def main():
    output=Path(os.environ.get('SCORIA_SCROLL_OUTPUT',ROOT/'rust/visual/native/settings-scroll-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'frames':{},'sizes':[],'error':None}
    fixture=json.loads((ROOT/'rust/visual/fixtures/settings-scroll.json').read_text())
    try:
        with Capture(Path(os.environ.get('SCORIA_SCROLL_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256
            for zoom in[.8,1.,1.25,2.]:exercise(ui,report,fixture,zoom)
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
