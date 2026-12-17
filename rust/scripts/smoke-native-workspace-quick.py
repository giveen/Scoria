#!/usr/bin/env python3
"""Main-new draft ownership across native Quick typing, send, hide and quit."""
import importlib.util,json,subprocess,threading,time
from pathlib import Path
from http.server import ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('workspace_quick',Path(__file__).with_name('smoke-native-quick.py'))
quick=importlib.util.module_from_spec(spec);spec.loader.exec_module(quick);state=quick.state
spec=importlib.util.spec_from_file_location('workspace_quick_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
def main():
    output=ROOT/'rust/visual/native/workspace-quick-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};children=[]
    server=ThreadingHTTPServer(('127.0.0.1',0),quick.Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            bus=subprocess.Popen(['dbus-daemon','--session','--nofork','--print-address=1'],stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,text=True,env=ui.env);children.append(bus);ui.env['DBUS_SESSION_BUS_ADDRESS']=bus.stdout.readline().strip()
            profile=ui.temporary/'workspace-quick';store=profile/'store';(store/'providers').mkdir(parents=True)
            (profile/'quick.json').write_text(json.dumps({'on':True,'shortcut':'Ctrl+Alt+Q','width':380,'height':540,'fx':.5,'fy':.46}))
            (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'quick-fixture','mode':'ask'}))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned quick peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'quick-fixture'}))
            f=state.Flow(ui,report,'workspace-quick').start('empty',profile);main_window=f.window;draft=store/'drafts/new.json';main_text='MAIN_NEW_OWNER_TEXT'
            def locate():
                result=state.capture.run(['xdotool','search','--all','--onlyvisible','--pid',str(f.process.pid),'--name','^Scoria Quick Chat$'],ui.env,check=False)
                return result.stdout.strip().splitlines()[-1] if result.returncode==0 and result.stdout.strip() else None
            def show():
                f.keys('ctrl+alt+q');state.wait(lambda:bool(locate()),'Quick shortcut did not show its window');f.window=locate();ui.expected_size=(380,540);state.capture.run(['xdotool','windowmove',f.window,'0','0'],ui.env);state.capture.run(['xdotool','windowfocus','--sync',f.window],ui.env);time.sleep(.4)
            try:
                f.click(630,500);f.text(main_text);state.wait(lambda:draft.exists() and state.read(draft).get('text')==main_text,'Main new composer did not autosave');before=state.read(draft)
                controls.click_word(f,'Split');controls.click_word(f,'Ask',min_x=800);f.text('SPLIT_UNSENT_OWNER');time.sleep(.4)
                f.check('Typing in a blank split never overwrites main new draft',state.read(draft)==before);f.shot('blank-split-owner')
                time.sleep(.5);show();f.text('Quick submitted ownership question');time.sleep(.4)
                f.check('Typing in a blank Quick peer never overwrites main new draft',state.read(draft)==before)
                f.keys('Return');f.expect_text('Quick reply completed','Owned Quick request completes')
                f.check('First Quick send never clears main new draft',state.read(draft)==before and len(quick.Peer.requests)==1)
                f.text('QUICK_UNSENT_MEMORY_ONLY');time.sleep(.4);f.keys('Escape');state.wait(lambda:not locate(),'Quick Escape did not hide it')
                f.check('Hiding Quick preserves main new draft',state.read(draft)==before)
                show();f.expect_text('QUICK_UNSENT_MEMORY_ONLY','Hidden Quick retains its own unsent text in memory');f.shot('quick-unsent')
                f.close();f.check('Quitting with Quick and blank split peers preserves main draft and writes no peer unsent text',state.read(draft)==before and all(b'QUICK_UNSENT_MEMORY_ONLY' not in path.read_bytes() and b'SPLIT_UNSENT_OWNER' not in path.read_bytes() for path in store.rglob('*.json')))
                ui.expected_size=(1280,840);f.start('empty',profile);f.expect_text(main_text,'Restart restores main draft after Quick shutdown');f.shot('main-restored')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:
        server.shutdown()
        for child in reversed(children):
            child.terminate()
            try:child.wait(timeout=3)
            except subprocess.TimeoutExpired:child.kill();child.wait()
        (output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
