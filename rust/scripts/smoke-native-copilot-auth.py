#!/usr/bin/env python3
"""Physical auth-fingerprint revocation with an owned CLI and private profile."""
import importlib.util,json,time,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('copilot_auth_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state

def main():
    output=ROOT/'rust/visual/native/copilot-auth-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    try:
        binary=Path(os.environ.get('SCORIA_COPILOT_BINARY',ROOT/'rust/app/target/debug/scoria'))
        with state.capture.NativeCapture(binary,output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256
            cli=ui.temporary/'copilot';cli.write_bytes((ROOT/'rust/app/tests/support/copilot_fixture.py').read_bytes());cli.chmod(0o700)
            options=cli.with_suffix('.config.json');options.write_text('{}')
            records=lambda:[json.loads(line)for line in cli.with_suffix('.log.jsonl').read_text().splitlines()]if cli.with_suffix('.log.jsonl').exists()else[]
            bad=ui.temporary/'malformed-config';(bad/'store/providers').mkdir(parents=True)
            for name in ['quick','awake','notify']:(bad/(name+'.json')).write_text('{"on":false}')
            (bad/'store/native-copilot.json').write_text('{"enabled":true}')
            (bad/'store/providers/copilot.json').write_text(json.dumps({'id':'copilot','kind':'copilot','base_url':str(cli),'model':'gpt-fixture'}))
            rejected=state.Flow(ui,report,'copilot-auth-guard').start('provider-copilot',bad)
            try:
                rejected.expect_text('was not found','Malformed provider config cannot fall back to an installed CLI under the fixture guard')
                rejected.check('Fixture admission is active and malformed config launches no CLI',ui.env['SCORIA_OWNED_CLI_ROOT']==str(ui.temporary)and not records());rejected.shot('malformed-no-fallback')
            finally:
                if rejected.process and rejected.process.poll()is None:
                    try:rejected.keys('ctrl+q')
                    except BaseException:pass
                rejected.close()
            profile=ui.temporary/'auth-profile';store=profile/'store';(store/'providers').mkdir(parents=True);workspace=ui.temporary/'workspace';workspace.mkdir()
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            prefs=store/'native-preferences.json';prefs.write_text(json.dumps({'provider':'copilot','model':'copilot:gpt-fixture','workspace':str(workspace),'mode':'ask'}));before=prefs.read_bytes()
            (store/'native-copilot.json').write_text('{"enabled":true}')
            config={'id':'copilot','name':'GitHub Copilot','kind':'copilot','base_url':str(cli),'model':'gpt-fixture'}
            (store/'providers/copilot.json').write_text(json.dumps(config))
            saved=json.loads((store/'providers/copilot.json').read_text());executable=Path(saved['base_url'])
            assert set(saved)=={'id','name','kind','base_url','model'}and all(isinstance(value,str)for value in saved.values())
            assert executable.is_absolute()and executable.is_file()and executable.samefile(cli)and executable.resolve().is_relative_to(ui.temporary.resolve())and os.access(executable,os.X_OK)
            f=state.Flow(ui,report,'copilot-auth').start('provider-copilot',profile)
            try:
                f.expect_text('@fixture-user','The opted-in private CLI account is ready')
                state.wait(lambda:bool(state.read(store/'native-models.json',[])),'Owned catalogue did not arrive')
                options.write_text(json.dumps({'v2':True,'tool_name':'write_file','tool_arguments':{'path':'old-auth.txt','content':'must not execute'}}))
                f.keys('Escape');f.click(650,482);f.text('Wait for approval using the original account');f.keys('Return');f.expect_text('Always allow','The original auth reply is waiting at a real native approval')
                entry=state.read(store/'index.json')['chats'][0];cwd=Path(entry['folder'])/(entry.get('space')or'');old_pid=cli.with_suffix('.pid').read_text();f.shot('old-auth-approval')
                controls.click_word(f,'Settings',max_x=320);controls.click_word(f,'Providers',min_x=260);controls.click_word(f,'Copilot',min_x=430)
                _,y=controls.word_point(f,'token',min_x=430,max_x=730);f.click(840,y+6);f.keys('ctrl+a');f.text('fixture-replacement-auth')
                state.wait(lambda:any(row.get('token')=='fixture-replacement-auth'for row in records()),'The debounced PAT model check did not use the new fingerprint')
                state.wait(lambda:not Path('/proc',old_pid).exists(),'The changed token left its old reply child alive')
                f.check('A debounced token change reaps the previous reply before Settings closes',not(cwd/'old-auth.txt').exists());f.shot('new-token-validated')
                f.keys('Escape');time.sleep(.5);f.check('The old pending approval is revoked without executing its file write','Always allow'not in f.ocr('revoked')and not(cwd/'old-auth.txt').exists());f.shot('old-approval-revoked')
                options.write_text(json.dumps({'v2':True,'tool_name':'write_file','tool_arguments':{'path':'new-auth.txt','content':'new approved account'}}))
                controls.click_word(f,'Ask',min_x=430,max_x=700);f.text('Use the new account for a fresh reply');f.keys('Return');f.expect_text('Always allow','A fresh reply can use the new auth fingerprint')
                new_pid=cli.with_suffix('.pid').read_text();f.check('The fresh reply uses a new owned process with the new token',new_pid!=old_pid and any(str(row.get('pid'))==new_pid and row.get('token')=='fixture-replacement-auth'for row in records()))
                controls.click_word(f,'Allow',last=True,min_x=400);state.wait(lambda:(cwd/'new-auth.txt').exists(),'New approved auth reply did not execute')
                f.expect_text('Completed fixture tool turn','The newly approved reply completes without replaying the old turn')
                f.check('Only the explicitly approved new-auth effect exists',(cwd/'new-auth.txt').read_text()=='new approved account'and not(cwd/'old-auth.txt').exists())
                f.check('Auth changes never replace the global preferred model',prefs.read_bytes()==before)
                f.check('Old and new replies each send one prompt',sum(row.get('method')=='session.send'for row in records())==2)
                f.check('The pasted fixture token is absent from profile JSON',all('fixture-replacement-auth'not in file.read_text()for file in profile.rglob('*.json')))
                f.shot('fresh-auth-complete')
            finally:
                report['owned_cli_events']=records()
                if f.process and f.process.poll()is None:
                    try:f.keys('ctrl+q')
                    except BaseException:pass
                f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
