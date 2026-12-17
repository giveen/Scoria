#!/usr/bin/env python3
"""Real native settings/routine state -> private logind D-Bus -> owned descriptor lifetime."""
import importlib.util
import json
from pathlib import Path
import time

ROOT=Path(__file__).resolve().parents[2]


def module(name,filename):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(filename))
    result=importlib.util.module_from_spec(spec);spec.loader.exec_module(result);return result


a=module('awake_attachments','smoke-native-attachments.py')
c=module('awake_controls','smoke-native-controls.py')


def read(path,default=None):
    try:return json.loads(path.read_text())
    except FileNotFoundError:return default


def main():
    output=ROOT/'rust/visual/native/awake-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'system_effects':'Private D-Bus daemon and fake logind; no host power service is contacted'}
    try:
        with a.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256;f=a.Smoke(ui,report)
            try:
                f.isolate_portals();address=ui.env['DBUS_SESSION_BUS_ADDRESS'];ui.env['DBUS_SYSTEM_BUS_ADDRESS']=address
                events=ui.temporary/'inhibit-events.json'
                f.child([str(ROOT/'rust/app/target/debug/examples/inhibit-fixture'),address,str(events)],'logind-fixture.log')
                a.wait(lambda:events.exists(),'Private logind fixture did not start')
                profile=ui.temporary/'profile';store=profile/'store';store.mkdir(parents=True)
                routines=store/'routines.json';routines.write_text(json.dumps({'version':1,'items':[]}))
                f.start(profile);time.sleep(1.4)
                f.check('Idle native app does not take a sleep inhibitor',not read(events)['events'] and read(events)['active']==0)
                at=int(time.time()*1000)+86400000
                item={'id':'awake-fixture','chat':'future-chat','text':'Future routine','paused':False,'next':at,'rule':{'kind':'once','at':at}}
                routines.write_text(json.dumps({'version':1,'items':[item]}))
                a.wait(lambda:read(events)['active']==1,'Live routine did not acquire an inhibitor')
                f.check('Live scheduled routine takes the original Linux sleep/idle/lid contract',read(events)['events'][-1]=={'what':'sleep:idle:handle-lid-switch','who':'Scoria','why':'Routines are on','mode':'block'})
                f.click(70,808)
                a.capture.run(['xdotool','mousemove','--window',f.window,'950','650','click','--repeat','10','--delay','90','5'],ui.env)
                time.sleep(.4);f.shot('general-awake-on')

                def toggle(word):
                    _,y=c.click_word(f,word);f.click(980,y)

                toggle('closed')
                a.wait(lambda:read(profile/'awake.json',{}).get('lid') is False,'Lid setting was not saved')
                a.wait(lambda:read(events)['events'][-1]['what']=='sleep:idle' and read(events)['active']==1,'Lid change did not replace the inhibitor')
                f.check('Physical lid switch replaces the descriptor and saves original awake.json',True)
                toggle('Keep')
                a.wait(lambda:read(profile/'awake.json',{}).get('on') is False and read(events)['active']==0,'Off switch did not release the inhibitor')
                f.check('Physical awake Off switch releases inhibition while keeping the routine',not read(routines)['items'][0]['paused'])
                f.shot('general-awake-off')
                f.key('Return')
                a.wait(lambda:read(profile/'awake.json',{}).get('on') is True and read(events)['active']==1,'Keyboard switch did not re-enable sleep inhibition')
                f.check('Focused native awake switch works with Enter',True)
                item['paused']=True;routines.write_text(json.dumps({'version':1,'items':[item]}))
                a.wait(lambda:read(events)['active']==0,'Paused routine did not release inhibition')
                f.check('Pausing the last live routine releases its inhibitor',True)
                item['paused']=False;routines.write_text(json.dumps({'version':1,'items':[item]}))
                a.wait(lambda:read(events)['active']==1,'Resumed routine did not restore inhibition')
                f.shot('general-awake-lid-off')
                f.restart(profile)
                a.wait(lambda:read(events)['active']==1 and read(events)['events'][-1]['what']=='sleep:idle','Restart did not restore saved wake settings')
                f.check('Restart restores persisted On and lid-Off configuration for live routines',read(profile/'awake.json')=={'on':True,'lid':False})
                f.close();a.wait(lambda:read(events)['active']==0,'Closing the app did not close its inhibitor descriptor')
                f.check('App termination releases its system descriptor without a surviving helper',True)
                report['logind_events']=read(events)
            finally:
                report['last_settings']=read(profile/'awake.json',{}) if 'profile' in locals() else {}
                report['last_logind']=read(events,{}) if 'events' in locals() else {}
                f.cleanup()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
