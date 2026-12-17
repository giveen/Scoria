#!/usr/bin/env python3
"""Scaled real file-drop/photo hit targets on disposable private software X11."""
import contextlib,importlib.util,json,os,time
from pathlib import Path
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
def module(name,file):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(file));value=importlib.util.module_from_spec(spec);spec.loader.exec_module(value);return value
size=module('size_smoke','smoke-native-size.py');photo=module('photo_smoke','smoke-native-photo.py');state=size.state
def main():
    output=ROOT/'rust/visual/native/size-media-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    size.Capture.display_size='3840x2160x24'
    try:
        with size.Capture(Path(os.environ.get('SCORIA_SIZE_BINARY','/tmp/scoria-size-pin/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            for zoom in [.8,1.,1.25,2.]:
                profile=ui.temporary/('media-'+str(zoom));profile.mkdir()
                for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
                (profile/'size.json').write_text(json.dumps({'choice':zoom}))
                flow=state.Flow(ui,report,'size-media-'+str(zoom)).start('empty',profile)
                def pixels(color):
                    path=output/flow.shot('pixels-'+color)
                    with Image.open(path).convert('RGB') as image:
                        mask=Image.new('L',image.size);mask.putdata([255 if ((color=='red' and 195<r<240 and 20<g<65 and 10<b<55)or(color=='blue' and 180<b<230 and 10<r<45 and 40<g<85))else 0 for r,g,b in image.get_flattened_data()]);return mask.getbbox()
                def geometry(color,wanted,label):
                    found=[None]
                    state.wait(lambda:bool(found.__setitem__(0,pixels(color))or found[0]),label)
                    # The RGB interior excludes the filtered/rounded image edge;
                    # its two logical-pixel allowance scales with the live zoom.
                    box=found[0];actual=(box[2]-box[0],box[3]-box[1]);flow.check(label,all(abs(a-b)<=max(3,2*zoom+1) for a,b in zip(actual,wanted)),{'actual':actual,'expected':wanted})
                try:
                    with contextlib.ExitStack() as cleanup:
                        dropper=photo.quick.attachments.Smoke(ui,report);dropper.window=flow.window;cleanup.callback(dropper.cleanup);dropper.start_drag_source()
                        dropper.drop([ROOT/'rust/visual/photo-fixtures/photo-one.png',ROOT/'rust/visual/photo-fixtures/photo-two.png'],x=650,y=730 if zoom==2. else 500)
                        state.wait(lambda:pixels('red') is not None,'Scaled dropped thumbnail absent',timeout=30)
                        box=pixels('red');flow.click((box[0]+box[2])//2,(box[1]+box[3])//2)
                        geometry('red',(240*zoom,160*zoom),'Thumbnail hit opens actual2.5-cap image at'+str(zoom))
                        flow.shot('small-open')
                        flow.keys('Right')
                        bounds=ui.geometry(flow.window);page_w=bounds['WIDTH']/zoom;page_h=bounds['HEIGHT']/zoom
                        factor=min((page_w-84)/1600,(max(page_h-56,200)-88)/900,2.5)
                        geometry('blue',(1600*factor*zoom,900*factor*zoom),'Navigation fits large photo in page coordinates at'+str(zoom))
                        flow.shot('large-open')
                        flow.keys('Home');geometry('red',(240*zoom,160*zoom),'Home preserves image stack at'+str(zoom))
                        flow.keys('Escape')
                        state.wait(lambda:pixels('red') is not None and pixels('red')[2]-pixels('red')[0]<150*zoom,'Closing scaled viewer retained modal pixels')
                        flow.check('Escape returns to same draft and live owner at'+str(zoom),flow.process.poll() is None)
                finally:flow.close()
    except Exception as error:report['error']=str(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
