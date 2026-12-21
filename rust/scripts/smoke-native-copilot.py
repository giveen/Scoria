#!/usr/bin/env python3
"""Physical Copilot accounts, catalogue and scoped agent tool turns using an owned CLI fixture."""
import importlib.util,json
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('copilot_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
def main():
    output=ROOT/'rust/visual/native/copilot-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            cli=ui.temporary/'copilot';cli.write_bytes((ROOT/'rust/app/tests/support/copilot_fixture.py').read_bytes());cli.chmod(0o700)
            options=cli.with_suffix('.config.json');options.write_text('{}')
            profile=ui.temporary/'copilot-profile';(profile/'store/providers').mkdir(parents=True)
            workspace=ui.temporary/'workspace';workspace.mkdir()
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'copilot','model':'copilot:gpt-fixture','workspace':str(workspace),'mode':'ask'}))
            (profile/'store/providers/copilot.json').write_text(json.dumps({'id':'copilot','name':'GitHub Copilot','base_url':str(cli),'kind':'copilot','model':'gpt-fixture'}))
            f=state.Flow(ui,report,'copilot').start('provider-copilot',profile)
            def account_action():
                _,y=controls.word_point(f,'GitHub',min_x=430,max_x=515);f.click(950,y+5)
            try:
                account_action()
                f.expect_text('@fixture-user','Native account check reads the official CLI authentication status')
                f.shot('connected')
                state.wait(lambda:bool(state.read(profile/'store/native-models.json',[])),'Native Copilot models did not persist')
                models=state.read(profile/'store/native-models.json')
                f.check('Native discovery preserves the source provider/model metadata',models[0]['id']=='copilot:gpt-fixture' and models[0]['provider']=='copilot' and models[0]['vision'] is True)
                f.shot('models-loaded')
                account_action()
                options.write_text(json.dumps({'authenticated':False}))
                account_action()
                f.expect_text('not signed in','Native settings show CLI sign-in refusal')
                f.shot('signed-out')
                # Source has no account Cancel button; stale-probe cancellation is
                # covered by smoke-native-copilot-card.py's actual token-edit action.
                options.write_text('{}');account_action()
                f.expect_text('@fixture-user','A new account check works after a refusal')
                f.check('Copilot account checks never write API credentials to the profile',all('fixture-copilot-secret' not in p.read_text() for p in profile.rglob('*.json')))
                options.write_text(json.dumps({'v2':True,'tool_name':'write_file','tool_arguments':{'path':'approved.txt','content':'Native physical Copilot fixture'}}))
                f.keys('Escape');f.click(650,482);f.text('Write the fixture file');f.keys('Return')
                f.expect_text('Always allow','A Copilot CLI tool request opens the native approval card')
                index=state.read(profile/'store/index.json')['chats'][0];cwd=Path(index['folder'])/(index.get('space') or '')
                f.check('Copilot cannot write a file before native approval',not (cwd/'approved.txt').exists())
                f.shot('write-awaiting-approval');controls.click_word(f,'Allow',last=True,min_x=400)
                state.wait(lambda:(cwd/'approved.txt').is_file(),'Approved Copilot file was not written')
                f.check('Native approval writes the exact file bytes inside the owned chat workspace',(cwd/'approved.txt').read_text()=='Native physical Copilot fixture' and cwd.is_relative_to(workspace))
                f.expect_text('Completed fixture tool turn','Copilot resumes the same native tool session to its answer')
                records=lambda:[json.loads(line) for line in cli.with_suffix('.log.jsonl').read_text().splitlines()]
                f.check('The approved native tool loop sends one CLI prompt',sum(record.get('method')=='session.send' for record in records())==1)
                f.shot('approved-tool-turn-complete')
                options.write_text(json.dumps({'tool_name':'write_file','tool_arguments':{'path':'denied.txt','content':'must not write'}}))
                f.click(650,750);f.text('Deny this file write');f.keys('Return')
                f.expect_text('Always allow','A later Copilot reply still asks before a write')
                controls.click_word(f,'Deny',min_x=400)
                chat=profile/'store/chats'/f"{index['id']}.json"
                state.wait(lambda:any(message.get('role')=='tool' and 'declined' in message.get('content','').lower() for message in state.read(chat)['messages']),'Denied Copilot tool result was not preserved')
                f.check('Native denial prevents the effect and is returned to the CLI',not (cwd/'denied.txt').exists())
                state.wait(lambda:sum(record.get('method')=='session.send' for record in records())==2,'Second reply did not use its own prompt')
                f.shot('denied-tool-turn')
                options.write_text(json.dumps({'stream_stall':True}))
                f.click(650,750);f.text('Wait until cancelled');f.keys('Return')
                state.wait(lambda:sum(record.get('method')=='session.send' for record in records())==3,'Stalled reply did not send its prompt')
                f.scroll('down',20)
                f.expect_text('Waiting for cancel','A stalled Copilot stream remains cancellable from the composer')
                pid=int(cli.with_suffix('.pid').read_text());f.click(1058,787)
                state.wait(lambda:not Path(f'/proc/{pid}').exists(),'Stopped Copilot reply child was not reaped')
                f.check('Stopping a native Copilot reply reaps its owned process',True)
                f.shot('stream-cancelled')
                # The cancellation status now remains visible below the composer.
                f.click(650,710);f.text('Quit while the owned CLI waits');f.keys('Return')
                state.wait(lambda:sum(record.get('method')=='session.send' for record in records())==4,'Quit fixture did not start its owned CLI prompt')
                pid=int(cli.with_suffix('.pid').read_text())
                f.keys('ctrl+q')
                state.wait(lambda:f.process.poll() is not None,'Ctrl+Q did not exit the native application')
                f.check('Physical Ctrl+Q exits the native application during a pending CLI reply',True)
                state.wait(lambda:not Path(f'/proc/{pid}').exists(),'App quit left its owned Copilot CLI alive')
                f.check('The application quit observer reaps its in-flight owned Copilot CLI',True)
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
