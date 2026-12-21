#!/usr/bin/env python3
"""Shared MCP ownership on a private display/profile and private stdio peer."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import time

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('manager_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

def alive(pid):
    try:os.kill(pid,0);return True
    except ProcessLookupError:return False

def main():
    output=Path(os.environ.get('SCORIA_MCP_MANAGER_OUTPUT',ROOT/'rust/visual/native/mcp-manager-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'scope':'Owned MCP lifecycle; existing form layout, not full Source card appearance parity.'}
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_MCP_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            home=ui.temporary/'home';home.mkdir()
            for key in ['HOME','USERPROFILE','APPDATA','LOCALAPPDATA','XDG_CONFIG_HOME','XDG_DATA_HOME']:ui.env[key]=str(home)
            peer=ui.temporary/'owned-mcp';shutil.copyfile(ROOT/'rust/app/tests/fixtures/mcp_manager_server.py',peer);peer.chmod(0o700)
            events=ui.temporary/'mcp-events';profile=ui.temporary/'profile';store=profile/'store';store.mkdir(parents=True)
            for name in ['awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            (profile/'quick.json').write_text(json.dumps({'on':True,'shortcut':'Ctrl+Alt+Q','width':380,'height':540}))
            def config(id,enabled=True,trusted=True,delay='0'):
                return {'id':id,'name':'Owned '+id,'transport':'stdio','command':str(peer),'args':[],'cwd':str(ui.temporary),'enabled':enabled,'trusted':trusted,'env':{'HOME':str(home),'SCORIA_MCP_MANAGER_LOG':str(events),'SCORIA_MCP_MANAGER_ID':id,'SCORIA_MCP_MANAGER_DELAY':delay}}
            configs=[config('shared'),config('untrusted',trusted=False),config('disabled',enabled=False)]
            (store/'native-mcp.json').write_text(json.dumps(configs))
            def records():return [json.loads(s) for s in events.read_text().splitlines()] if events.exists() else []
            def starts():return [r for r in records() if r.get('started')]
            def quit(f):
                f.keys('ctrl+q');f.process.wait(timeout=15)
                state.wait(lambda:all(not alive(r['pid']) for r in starts()),'Owned MCP children survived application quit')
            f=state.Flow(ui,report,'mcp-manager').start('settings-mcp',profile)
            try:
                state.wait(lambda:any(r.get('method')=='prompts/list' for r in records()),'Trusted enabled startup did not initialize')
                f.expect_text('Connected','Trusted saved server connects at startup without a new approval')
                f.check('Untrusted and disabled saved servers never spawn',len(starts())==1 and starts()[0]['server']=='shared')
                f.shot('startup-connected')
                x,y=controls.word_point(f,'shared',min_x=430);f.click(978,y)
                state.wait(lambda:not alive(starts()[0]['pid']),'Disconnect did not reap owned server')
                f.check('Source server switch disables while preserving explicit trust',not state.read(store/'native-mcp.json')[0]['enabled'] and state.read(store/'native-mcp.json')[0]['trusted'])
                f.click(978,y)
                state.wait(lambda:len(starts())==2,'Reconnect did not create a fresh owned session')
                f.expect_text('Connected','Reconnect publishes the new session')
                f.check('Reconnect never overlaps the previous server',all(not r['overlap'] for r in starts()))
                f.keys('Escape');f.click(1205,26);time.sleep(.6)
                f.check('The split control opens a second composer',f.ocr('split-composers').casefold().count('ask anything')>=2)
                f.shot('split-shared')
                f.check('Opening split does not create another MCP process',len(starts())==2)
                f.keys('ctrl+alt+q');time.sleep(.8)
                result=state.capture.run(['xdotool','search','--all','--onlyvisible','--pid',str(f.process.pid),'--name','^Scoria Quick Chat$'],ui.env,check=False)
                f.check('Quick opens under the owned profile',result.returncode==0 and bool(result.stdout.strip()))
                quick=result.stdout.strip().splitlines()[-1]
                original_size=ui.expected_size
                ui.expected_size=(380,540);ui.shot(quick,'mcp-manager-quick-shared');ui.expected_size=original_size
                f.check('Quick shares the existing connection',len(starts())==2)
                state.capture.run(['xdotool','windowfocus','--sync',f.window],ui.env)
                quit(f);f.check('Application quit reaps the one shared owned server',True)
            finally:f.close()
            f=state.Flow(ui,report,'mcp-restart').start('settings-mcp',profile)
            try:
                state.wait(lambda:len(starts())==3,'Restart failed to reconnect trusted enabled saved server')
                f.expect_text('Connected','Restart reconnects exactly one shared server')
                quit(f)
            finally:f.close()
            (store/'native-mcp.json').write_text(json.dumps([config('stalled',delay='20')]))
            f=state.Flow(ui,report,'mcp-stalled').start('settings-mcp',profile)
            try:
                state.wait(lambda:any(r['server']=='stalled' and r.get('method')=='initialize' for r in records()),'Owned delayed initialization never started')
                f.shot('connecting');start=time.monotonic();quit(f)
                f.check('Quit during initialization cancels and reaps without waiting for the server delay',time.monotonic()-start<12)
            finally:f.close()
            report['starts']=starts()
    except Exception as error:report['error']=str(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
