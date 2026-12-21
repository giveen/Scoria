#!/usr/bin/env python3
"""Physical Source Rules vertical threshold on owned X11 windows, at four app sizes."""
import importlib.util,json,math,os,time
from pathlib import Path
from PIL import Image,ImageChops
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('rules_editor',Path(__file__).with_name('smoke-native-rules-editor.py'));r=importlib.util.module_from_spec(spec);spec.loader.exec_module(r)
class Capture(r.cap.NativeCapture):display_size='3000x2000x24'
class Flow(r.Flow):
    zoom=1.
    def click(self,x,y):super().click(round(x*self.zoom),round(y*self.zoom))
    def drag(self,x,y,to_x,to_y):super().drag(round(x*self.zoom),round(y*self.zoom),round(to_x*self.zoom),round(to_y*self.zoom))
    def move_to(self,x,y):
        r.cap.run(['xdotool','mousemove','--window',self.window,str(round(x*self.zoom)),str(round(y*self.zoom))],self.ui.env);time.sleep(.3)
    def hold(self,dx,dy):
        x,y=round(900*self.zoom),round(424*self.zoom)
        r.cap.run(['xdotool','mousemove','--window',self.window,str(x),str(y),'mousedown','1','mousemove','--window',self.window,str(x+dx),str(y+dy)],self.ui.env);time.sleep(.25)
    def release(self):r.cap.run(['xdotool','mouseup','1'],self.ui.env);time.sleep(.25)
    def frame(self,name):
        file=self.ui.shot(self.window,name)
        return self.ui.output/file
def main():
    output=Path(os.environ.get('SCORIA_RULES_GESTURE_OUTPUT',ROOT/'rust/visual/native/rules-gesture-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'sizes':[]}
    fixture=json.loads(r.FIXTURE.read_text());rule=dict(fixture['editor']);rule.pop('ccIf',None);rule['if']=[];rule['then']=[{'type':'context','text':'Owned first action'},{'type':'notify','text':'Owned second action'}]
    try:
        with Capture(Path(os.environ.get('SCORIA_RULES_GESTURE_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256
            for zoom in [.8,1.,1.25,2.]:
                ui.window_size=(round(1280*zoom),round(840*zoom));ui.expected_size=ui.window_size
                path=r.profile(ui,'size-'+str(zoom),[rule]);(path/'size.json').write_text(json.dumps({'choice':zoom}))
                f=Flow(ui,report,path);f.zoom=zoom
                try:
                    f.click(520,420);f.move_to(900,424);hover=f.frame('size-'+str(zoom)+'-hover')
                    below=max(0,math.ceil(5*zoom)-1);at=math.ceil(5*zoom)
                    f.hold(0,below);before=f.frame('size-'+str(zoom)+'-below');f.release()
                    f.hold(0,at);lifted=f.frame('size-'+str(zoom)+'-lifted')
                    with Image.open(hover)as h,Image.open(before)as a,Image.open(lifted)as b:
                        hover_box=ImageChops.difference(h.convert('RGB'),a.convert('RGB')).getbbox()
                        lift_box=ImageChops.difference(a.convert('RGB'),b.convert('RGB')).getbbox()
                        f.check('Size '+str(zoom)+': below five design points does not lift',hover_box is None)
                        f.check('Size '+str(zoom)+': five design points lifts the block clone across its width',lift_box is not None and lift_box[2]-lift_box[0]>=round(260*zoom))
                    f.release();f.click(982,174)
                    f.check('Size '+str(zoom)+': a lift without crossing a neighbor keeps order',[a['type']for a in f.rules()[0]['then']]==['context','notify'])
                    f.click(520,420);f.hold(round(100*zoom),0);horizontal=f.frame('size-'+str(zoom)+'-horizontal');f.release();f.click(982,174)
                    f.check('Size '+str(zoom)+': horizontal motion never reorders Source blocks',[a['type']for a in f.rules()[0]['then']]==['context','notify'])
                    f.click(520,420);f.drag(900,424,900,342);f.click(982,174)
                    r.wait(lambda:f.rules()[0]['then'][0]['type']=='notify','Vertical block center did not pass its neighbor')
                    f.check('Size '+str(zoom)+': crossing the frozen neighbor center persists order',[a['type']for a in f.rules()[0]['then']]==['notify','context'])
                    report['sizes'].append({'zoom':zoom,'window':list(ui.window_size),'below_window_points':below,'lift_window_points':at,'frames':[hover.name,before.name,lifted.name,horizontal.name]})
                finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
