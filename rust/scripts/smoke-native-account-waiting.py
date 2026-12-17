#!/usr/bin/env python3
"""Real shared gradient component: motion, removal, reduced motion, resume."""
import importlib.util,json,time,os
from pathlib import Path
from PIL import Image,ImageChops
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('wave_state',Path(__file__).with_name('smoke-native-state.py'))
state=importlib.util.module_from_spec(spec);spec.loader.exec_module(state)
def main():
    output=Path(os.environ.get('SCORIA_WAITING_OUTPUT',ROOT/'rust/visual/native/account-waiting-smoke'));output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_WAITING_BINARY',ROOT/'rust/app/target/debug/examples/account-waiting-fixture')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'wave-profile';profile.mkdir()
            f=state.Flow(ui,report,'account-waiting').start('empty',profile);counter=profile/'store/wave-frames.json'
            def stats():return state.read(counter,{})
            try:
                state.wait(lambda:stats().get('frames',0)>=4,'Animated component did not render live frames')
                a=f.shot('moving-a');before=stats()['frames'];time.sleep(.65);b=f.shot('moving-b');after=stats()['frames']
                f.check('The native component schedules and renders changing live frames',after-before>=4)
                with Image.open(output/a)as first,Image.open(output/b)as second:
                    f.check('The actual waiting glyph pixels move across the shared component',ImageChops.difference(first.convert('RGB').crop((60,100,320,175)),second.convert('RGB').crop((60,100,320,175))).getbbox()is not None)
                report['active_frames']=after-before
                f.keys('h');state.wait(lambda:stats().get('show')is False,'Hide did not remove the component');time.sleep(.7);before=stats()['frames'];time.sleep(.8);after=stats()['frames']
                f.check('Removing the waiting element stops its frame requests',after-before<=1);report['hidden_frames']=after-before;f.shot('hidden')
                f.keys('h');state.wait(lambda:stats().get('show')is True,'Show did not restore the component');before=stats()['frames'];time.sleep(.7)
                f.check('A new visible waiting element resumes its owned animation',stats()['frames']-before>=4)
                f.keys('m');state.wait(lambda:stats().get('reduced')is True,'GPUI reduced-motion preference was not applied');time.sleep(.7);before=stats()['frames'];a=f.shot('reduced-a');time.sleep(.8);b=f.shot('reduced-b');after=stats()['frames']
                f.check('Reduced motion leaves a static frame without requesting more frames',after-before<=1);report['reduced_frames']=after-before
                with Image.open(output/a)as first,Image.open(output/b)as second:
                    f.check('Reduced-motion full frames are pixel-stable',first.convert('RGB').tobytes()==second.convert('RGB').tobytes())
                f.keys('m');state.wait(lambda:stats().get('reduced')is False,'Motion preference did not reset');before=stats()['frames'];time.sleep(.7)
                f.check('Re-enabling motion resumes the same native component',stats()['frames']-before>=4);f.shot('resumed')
                f.keys('ctrl+q');state.wait(lambda:f.process.poll()is not None,'Owned fixture did not quit');f.check('Physical quit drops the animation owner cleanly',True)
            finally:
                if f.process and f.process.poll()is None:
                    try:f.keys('ctrl+q')
                    except BaseException:pass
                f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
