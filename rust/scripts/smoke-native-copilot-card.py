#!/usr/bin/env python3
"""Source Copilot card actions with a private official-protocol fixture only."""
import importlib.util,json,os,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('copilot_card_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
def main():
    output=Path(os.environ.get('SCORIA_COPILOT_CARD_OUTPUT',ROOT/'rust/visual/native/copilot-card-smoke'));output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_COPILOT_BINARY',str(ROOT/'rust/app/target/debug/scoria'))),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;cli=ui.temporary/'copilot';cli.write_bytes((ROOT/'rust/app/tests/support/copilot_fixture.py').read_bytes());cli.chmod(0o700);options=cli.with_suffix('.config.json');options.write_text('{}')
            profile=ui.temporary/'copilot-card';store=profile/'store';(store/'providers').mkdir(parents=True);workspace=ui.temporary/'workspace';workspace.mkdir()
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            prefs=store/'native-preferences.json';prefs.write_text(json.dumps({'provider':'copilot','model':'copilot:gpt-fixture','workspace':str(workspace),'mode':'ask'}));preferences=prefs.read_bytes();(store/'providers/copilot.json').write_text(json.dumps({'id':'copilot','name':'GitHub Copilot','base_url':str(cli),'kind':'copilot','model':'gpt-fixture','opaqueProviderMetadata':{'keep':True}}))
            records=lambda:[json.loads(line)for line in cli.with_suffix('.log.jsonl').read_text().splitlines()]if cli.with_suffix('.log.jsonl').exists()else[]
            f=state.Flow(ui,report,'copilot-card').start('provider-copilot',profile)
            def click(text):
                _,y=controls.word_point(f,'GitHub',min_x=430,max_x=515);f.click(950,y+5)
            def token(text):
                _,y=controls.word_point(f,'token',min_x=430,max_x=730);f.click(840,y+6);f.keys('ctrl+a');f.text(text)if text else f.keys('BackSpace');return y+6
            try:
                f.shot('idle');f.check('An unconnected card never probes or reads the official CLI',not records());observed=f.ocr('source-controls');f.check('Source card has account and optional token controls without generic provider fields',all(text not in observed for text in ['Server address','CLI path','Save provider','Refresh account','Refresh models']))
                if '--probe'in __import__('sys').argv:return
                options.write_text('{"authenticated":false}');click('Connect');f.expect_text('not signed in','CLI refusal uses the original translated sign-in explanation');f.check('A refused CLI connection never enables the provider',not state.read(store/'native-copilot.json',{}).get('enabled'));f.shot('cli-refused')
                options.write_text('{}');click('Connect');f.expect_text('@fixture-user','Connect displays the official CLI account');state.wait(lambda:bool(state.read(store/'native-models.json',[])),'Source Connect did not refresh models');f.expect_text('1 models','Successful account connection shows its catalogue count');f.check('Connect persists only the app opt-in flag',state.read(store/'native-copilot.json')['enabled']is True);f.shot('cli-connected');models=(store/'native-models.json').read_bytes();click('Disconnect');f.expect_text('Not connected','Disconnect disables CLI-only Copilot availability');f.check('Disconnect retains CLI sign-in and cached catalogue',options.read_text()=='{}'and(store/'native-models.json').read_bytes()==models and state.read(store/'native-copilot.json')['enabled']is False);f.shot('cli-disconnected')
                options.write_text('{"stall":"auth.getStatus"}');click('Connect');f.expect_text('Checking Copilot CLI','The original waiting account state remains responsive');f.shot('cli-waiting');state.wait(lambda:cli.with_suffix('.pid').exists(),'Owned stalled CLI did not start');old_pid=cli.with_suffix('.pid').read_text();options.write_text('{}');key_y=token('fixture-card-pat');state.wait(lambda:not Path('/proc',old_pid).exists(),'Token edit did not cancel and reap old account probe');f.check('An edited token cannot accept a stale CLI account result',True);f.expect_text('1 models','Optional token validation enables its source catalogue route');f.check('Token validation leaves the CLI account row disconnected','Disconnect'not in f.ocr('token-route'));f.shot('token-accepted')
                f.click(980,key_y);f.expect_text('fixture-card-pat','The native token eye reveals only after activation');f.keys('space');f.check('Keyboard activation conceals the token','fixture-card-pat'not in f.ocr('token-concealed'));f.shot('token-concealed')
                click('Connect');f.expect_text('@fixture-user','Connect can explicitly enable the validated token account');click('Disconnect');f.expect_text('1 models','Disconnect retains an accepted optional-token route');f.check('Token disconnect clears only the CLI-enabled flag',state.read(store/'native-copilot.json')['enabled']is False);f.shot('token-disconnected')
                token('');before=len([row for row in records()if row.get('method')=='auth.getStatus']);f.expect_text('Not connected','Clearing the token removes its accepted badge');time.sleep(.7);f.check('An empty token with CLI disabled never falls back to the real CLI',len([row for row in records()if row.get('method')=='auth.getStatus'])==before)
                options.write_text('{"authenticated":false}');token('fixture-rejected-pat');f.expect_text('accept the API key','Rejected PAT uses the original provider-error wording');f.expect_text('Not connected','An invalid token cannot retain accepted account state');f.shot('token-rejected');token('');options.write_text('{}');click('Connect');f.expect_text('@fixture-user','CLI account reconnects after a rejected optional token')
                f.check('Account/card operations preserve global preference and opaque provider metadata',prefs.read_bytes()==preferences and state.read(store/'providers/copilot.json')['opaqueProviderMetadata']=={'keep':True});f.check('No CLI login/logout or device-auth request is invented',all(row.get('method')not in ['auth.login','auth.logout','auth.startDeviceFlow']for row in records()));f.check('No optional token is written into profile JSON',all('fixture-card-pat'not in file.read_text()and'fixture-rejected-pat'not in file.read_text()for file in profile.rglob('*.json')))
                options.write_text(json.dumps({'v2':True,'tool_name':'write_file','tool_arguments':{'path':'after-disconnect.txt','content':'must not write'}}));f.keys('Escape');f.click(650,482);f.text('Disconnect while native approval waits');f.keys('Return');f.expect_text('Always allow','A Copilot tool turn still uses the native approval gate');entry=state.read(store/'index.json')['chats'][0];target=Path(entry['folder'])/(entry.get('space')or'')/'after-disconnect.txt';f.check('Approval has not executed before disconnect',not target.exists());f.shot('approval-pending')
                controls.click_word(f,'Settings',max_x=320);controls.click_word(f,'Providers',min_x=260);controls.click_word(f,'Copilot',min_x=430);click('Disconnect');state.wait(lambda:all(not Path('/proc',str(row['pid'])).exists()for row in records()if'pid'in row),'Disconnect did not reap the owned pending process before settings closed');f.check('Disconnect stops the owned pending process while settings remain open',not target.exists());f.keys('Escape');time.sleep(.7);f.check('Source Disconnect cancels the owned turn and removes its pending approval',not target.exists()and'Always allow'not in f.ocr('approval-revoked'));f.shot('approval-revoked');f.check('Disconnect preserves the requested global model after revoking a turn',state.read(prefs)['model']=='copilot:gpt-fixture')
            finally:
                if f.process and f.process.poll()is None:
                    try:f.keys('ctrl+q')
                    except BaseException:pass
                f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
