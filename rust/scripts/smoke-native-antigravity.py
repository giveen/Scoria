#!/usr/bin/env python3
"""Physical Antigravity account/model/chat flows against an owned, isolated ACP fixture."""
import importlib.util,json,os
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('agy_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
def await_paint(flow):
    def painted():
        try:return 'Antigravity'in flow.ocr('wait')
        except RuntimeError as error:
            if 'window is blank'not in str(error):raise
            return False
    state.wait(painted,'The account card never painted its actual title')
def main():
    output=ROOT/'rust/visual/native/antigravity-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_AGY_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            cli=ui.temporary/'agy';cli.write_bytes((ROOT/'rust/app/tests/support/antigravity_fixture.py').read_bytes());cli.chmod(0o700)
            options=cli.with_suffix('.config.json')
            def configure(value):options.write_text(json.dumps({'context':128000,**value}))
            configure({'permission':True})
            profile=ui.temporary/'agy-profile';(profile/'store/providers').mkdir(parents=True)
            workspace=ui.temporary/'workspace';workspace.mkdir()
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'antigravity','model':'antigravity:fixture-model','workspace':str(workspace),'mode':'ask'}))
            (profile/'store/providers/antigravity.json').write_text(json.dumps({'id':'antigravity','name':'Antigravity','base_url':str(cli),'kind':'acp','model':'fixture-model'}))
            saved=json.loads((profile/'store/providers/antigravity.json').read_text())
            assert all(isinstance(saved[key],str)for key in ['id','name','base_url','kind','model'])
            assert Path(saved['base_url']).samefile(cli)and cli.is_absolute()and cli.is_file()and not cli.is_symlink()and cli.resolve().is_relative_to(ui.temporary.resolve())and os.access(cli,os.X_OK)
            f=state.Flow(ui,report,'antigravity').start('provider-antigravity',profile)
            await_paint(f)
            try:
                _,y=controls.word_point(f,'Antigravity',min_x=430,max_x=480);f.click(950,y+6)
                f.expect_text('Connected via agy','The native account check reaches the official ACP initialization and probe')
                f.shot('connected')
                # Source Connect refreshes the catalogue without a separate generic button.
                state.wait(lambda:bool(state.read(profile/'store/native-models.json',[])),'AGY native models did not persist')
                models=state.read(profile/'store/native-models.json')
                f.check('Native model discovery preserves source effort, vision and context metadata',models[0]['id']=='antigravity:fixture-model' and models[0]['context']==128000 and models[0]['efforts']==['none','low','medium','high','xhigh','max'])
                f.shot('models-loaded')
                records=lambda:[json.loads(line) for line in cli.with_suffix('.log.jsonl').read_text().splitlines()]
                f.keys('Escape');f.click(650,482);f.text('First fixture prompt');f.keys('Return')
                f.expect_text('Fixture reply','An Antigravity harness response streams into the native conversation')
                index=state.read(profile/'store/index.json')['chats'][0];chat=profile/'store/chats'/f"{index['id']}.json"
                state.wait(lambda:state.read(profile/'store/index.json')['chats'][0].get('agySessionId'),'Native conversation fingerprint did not persist')
                f.check('Source session fingerprints are saved with the chat record',all(name in state.read(profile/'store/index.json')['chats'][0] for name in ['agySessionId','agyHash','agyCount','agySystemHash']))
                f.shot('first-turn')
                f.click(650,750);f.text('Second fixture prompt');f.keys('Return')
                state.wait(lambda:sum(r.get('method')=='session/prompt' for r in records())==2,'Second native prompt did not run')
                state.wait(lambda:len([m for m in state.read(chat)['messages'] if m.get('role')=='assistant' and m.get('content')=='Fixture reply'])==2,'Second native answer did not persist')
                prompts=[r for r in records() if r.get('method')=='session/prompt']
                f.check('A later native user turn keeps the harness session and sends only its exact new tail',prompts[0]['params']['sessionId']==prompts[1]['params']['sessionId'] and 'First fixture prompt' not in json.dumps(prompts[1]['params']['prompt']))
                f.check('Concurrent account probes and chats share the one official warm ACP process',sum(r.get('spawn')==['acp'] for r in records())==1)
                f.check('Harness permissions use source allow-once selection while unoffered client filesystem stays denied',any(r.get('result',{}).get('outcome',{}).get('optionId')=='once' for r in records()) and any(r.get('error',{}).get('code')==-32601 for r in records()))
                f.shot('retained-session')
                f.click(650,750);f.text('/')
                f.expect_text('Fixture command','ACP available commands appear as native slash suggestions')
                f.shot('slash-suggestions');f.keys('ctrl+a','BackSpace')
                configure({'images':True})
                f.text('Return a fixture picture');f.keys('Return')
                state.wait(lambda:any(m.get('nativeGeneratedImages') for m in state.read(chat)['messages']),'The harness picture was not retained as a source image step')
                f.check('Inline harness images become a native image step for display and later model context',any(m.get('nativeGeneratedImages',[{}])[0].get('url','').startswith('data:image/png;base64,') for m in state.read(chat)['messages'] if m.get('nativeGeneratedImages')))
                f.scroll('down',20);f.shot('generated-image')
                configure({'stalled':True})
                f.click(650,750);f.text('Cancel this stalled harness');f.keys('Return')
                state.wait(lambda:sum(r.get('method')=='session/prompt' for r in records())==4,'Cancellation fixture did not start')
                cancelled=next(r for r in reversed(records()) if r.get('method')=='session/prompt')['params']['sessionId']
                f.expect_text('Fixture harness tool','Pending harness tool activity remains visible while the native turn waits')
                f.shot('before-stream-cancel')
                # The observed activity line reserves the bottom 40px, moving
                # the red End button above the resting composer's send row.
                f.click(1040,745)
                state.wait(lambda:any(r.get('method')=='session/cancel' for r in records()),'Stop did not send ACP session/cancel')
                state.wait(lambda:any(r.get('method')=='session/close' and r['params']['sessionId']==cancelled for r in records()),'Cancelled session did not close')
                f.expect_text('Request cancelled','The native UI finishes cancellation before the next user turn')
                f.check('Stopping a stalled native reply sends session cancellation without retrying the prompt',sum(r.get('method')=='session/prompt' for r in records())==4)
                f.shot('stream-cancelled')
                f.click(650,710);f.text('Quit during the stalled harness');f.keys('Return')
                state.wait(lambda:sum(r.get('method')=='session/prompt' for r in records())==5,'Stalled native prompt did not start')
                pid=next(r['pid'] for r in records() if r.get('spawn')==['acp'])
                f.keys('ctrl+q');state.wait(lambda:f.process.poll() is not None,'Ctrl+Q did not exit native app')
                f.check('Physical Ctrl+Q exits while the harness prompt is pending',True)
                state.wait(lambda:not Path(f'/proc/{pid}').exists(),'Native quit left its owned Antigravity CLI alive')
                f.check('Application shutdown reaps its own warm ACP process',True)
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
