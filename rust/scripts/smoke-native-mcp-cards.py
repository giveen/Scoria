#!/usr/bin/env python3
"""Source MCP card controls on an owned profile/stdio server and private display."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import time

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('mcp_card_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

def alive(pid):
    try:os.kill(pid,0);return True
    except ProcessLookupError:return False

def main():
    output=Path(os.environ.get('SCORIA_MCP_CARD_OUTPUT',ROOT/'rust/visual/native/mcp-card-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'screens':{}}
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_MCP_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            home=ui.temporary/'home';home.mkdir()
            for key in ['HOME','USERPROFILE','APPDATA','LOCALAPPDATA','XDG_CONFIG_HOME','XDG_DATA_HOME']:ui.env[key]=str(home)
            peer=ui.temporary/'owned-mcp';shutil.copyfile(ROOT/'rust/app/tests/fixtures/mcp_manager_server.py',peer);peer.chmod(0o700)
            events=ui.temporary/'events';profile=ui.temporary/'profile';store=profile/'store';store.mkdir(parents=True)
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            config={'id':'owned','name':'Owned filesystem','transport':'stdio','command':str(peer),'args':[],'cwd':str(ui.temporary),'enabled':True,'trusted':True,'disabledTools':[],'env':{'HOME':str(home),'SCORIA_MCP_MANAGER_LOG':str(events),'SCORIA_MCP_MANAGER_ID':'owned','SCORIA_MCP_MANAGER_DUPLICATE_RESOURCES':'1','SCORIA_MCP_MANAGER_RICH_CATALOGUE':'1'}}
            (store/'native-mcp.json').write_text(json.dumps([config]))
            discovered={'mcpServers':{'Owned discovered':{'command':str(peer),'env':{**config['env'],'SCORIA_MCP_MANAGER_ID':'discovered'}}}}
            (home/'.cursor').mkdir();(home/'.cursor/mcp.json').write_text(json.dumps(discovered))
            def records():return [json.loads(line) for line in events.read_text().splitlines()] if events.exists() else []
            def starts():return [r for r in records() if r.get('started')]
            def shot(f,name):
                state.capture.run(['xdotool','mousemove','--window',f.window,'360','110'],ui.env)
                time.sleep(.15);report['screens'][name]=f.shot(name)
            f=state.Flow(ui,report,'mcp-card').start('settings-mcp',profile)
            try:
                f.expect_text('Connected','Saved approved server connects before the card renders its catalogue')
                shot(f,'cards')
                controls.click_word(f,'Tools',min_x=430);f.expect_text('blocked','Inspect expands the actual two-tool catalogue');f.expect_text('destructive','Actual server tool annotations appear as Source badges');shot(f,'tools')
                # Exact Source drawer switch at the right of the first tool row.
                x,y=controls.word_point(f,'echo',min_x=430);f.click(967,y)
                state.wait(lambda:state.read(store/'native-mcp.json')[0]['disabledTools']==['echo'],'Tool switch did not persist')
                f.expect_text('1/2','Tool switch updates the enabled/total caption')
                state.capture.run(['xdotool','keydown','space'],ui.env);time.sleep(.3)
                f.check('Holding Space does not prematurely activate the focused switch',state.read(store/'native-mcp.json')[0]['disabledTools']==['echo'])
                state.capture.run(['xdotool','keyup','space'],ui.env)
                state.wait(lambda:not state.read(store/'native-mcp.json')[0]['disabledTools'],'Keyboard tool re-enable did not persist')
                time.sleep(.3)
                f.check('Space release activates the focused switch exactly once',not state.read(store/'native-mcp.json')[0]['disabledTools'])
                f.keys('Tab');f.keys('space')
                state.wait(lambda:state.read(store/'native-mcp.json')[0]['disabledTools']==['blocked'],'Tab did not reach the next tool switch')
                f.check('Tab traverses the actual catalogue switches in visible order',True)
                f.keys('space');state.wait(lambda:not state.read(store/'native-mcp.json')[0]['disabledTools'],'Focused second tool did not re-enable')
                f.check('Tool toggles reuse the connection',len(starts())==1)
                controls.click_word(f,'Resources',min_x=430);f.expect_text('other-note','Resource tab preserves duplicate display names under separate resource URIs');shot(f,'resources')
                controls.click_word(f,'Preview',min_x=430);f.expect_text('Owned manager resource','Resource Preview reads from the owned live MCP peer');shot(f,'preview')
                controls.click_word(f,'Prompts',min_x=430);f.expect_text('hello','Prompts tab displays the actual server prompt');f.expect_text('detail','Prompt argument pills preserve actual server metadata');shot(f,'prompts')
                controls.click_word(f,'Tools',min_x=430);controls.click_word(f,'Discover',min_x=430)
                f.expect_text('Owned discovered','Explicit discovery reads the private Cursor fixture');shot(f,'discovery')
                f.click(968,336) # Source-discovered Add button: private row, measured in paired DOM capture.
                state.wait(lambda:len(state.read(store/'native-mcp.json'))==2,'Discovered Add did not persist')
                f.check('Discovered Add remains untrusted and does not launch a process',not state.read(store/'native-mcp.json')[1]['trusted'] and len(starts())==1)
                controls.click_word(f,'Close',min_x=430)
                # Enabling/disabling the trusted card uses the Source switch, never mutates identity.
                x,y=controls.word_point(f,'filesystem',min_x=430);f.click(968,y)
                state.wait(lambda:not state.read(store/'native-mcp.json')[0]['enabled'],'Server switch did not disable')
                state.wait(lambda:not alive(starts()[0]['pid']),'Disabled owned server was not reaped')
                f.check('Server switch retains explicit trust and command',state.read(store/'native-mcp.json')[0]['trusted'] and state.read(store/'native-mcp.json')[0]['command']==str(peer))
                f.click(968,y);state.wait(lambda:len(starts())==2,'Re-enable did not reconnect approved server')
                f.check('Re-enable cannot overlap previous owned process',not starts()[-1]['overlap'])
                f.keys('ctrl+q');f.process.wait(timeout=15);state.wait(lambda:all(not alive(r['pid']) for r in starts()),'Owned MCP child survived application quit')
                f.check('Closing the application reaps its owned connection',True)
            finally:f.close()
            for phase in ['disabled','connecting','error']:
                current=json.loads(json.dumps(config));current['enabled']=phase!='disabled'
                if phase=='connecting':current['env']['SCORIA_MCP_MANAGER_DELAY']='20'
                if phase=='error':current['env']['SCORIA_MCP_MANAGER_FAIL']='1'
                (store/'native-mcp.json').write_text(json.dumps([current]))
                f=state.Flow(ui,report,'mcp-card-'+phase).start('settings-mcp',profile)
                try:
                    f.expect_text({'disabled':'Disconnected','connecting':'Connecting','error':'Owned fixture refused'}[phase],f'Actual owned {phase} card state is visible')
                    if phase=='error':f.expect_text('initialization','Source-width refusal text wraps without losing the message')
                    shot(f,phase)
                    f.keys('ctrl+q');f.process.wait(timeout=15);state.wait(lambda:all(not alive(r['pid']) for r in starts()),f'{phase} child survived quit')
                finally:f.close()
            runtime={'status':'connected','activeTransport':'stdio','error':'','stderr':[],'serverInfo':{'name':'owned-manager','version':'1'},'capabilities':{'tools':{'listChanged':True},'resources':{'listChanged':True},'prompts':{'listChanged':True}},'tools':[{'name':'echo','inputSchema':{'type':'object'},'description':'Owned echo'},{'name':'blocked','inputSchema':{'type':'object'}}],'resources':[{'uri':'fixture://note','name':'Note'},{'uri':'fixture://other-note','name':'Note'}],'resourceTemplates':[{'uriTemplate':'fixture://note/{id}','name':'Note'}],'prompts':[{'name':'hello','description':'Owned prompt'}]}
            runtime['tools'][0]['annotations']={'readOnlyHint':True};runtime['tools'][1]['annotations']={'destructiveHint':True}
            for resource in runtime['resources']:resource['mimeType']='text/plain'
            runtime['prompts'][0]['arguments']=[{'name':'name','required':True},{'name':'detail'}]
            fixture={'servers':[config],'runtimes':{'owned':runtime},'discovery':{'.cursor/mcp.json':discovered}}
            (output/'source-fixture.json').write_text(json.dumps(fixture,indent=2)+'\n')
    except Exception as error:report['error']=str(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
