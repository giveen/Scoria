#!/usr/bin/env python3
"""Observe actual transcript rendering with identical Source fixture messages."""
import importlib.util, json, os
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('typography_controls', Path(__file__).with_name('smoke-native-controls.py'))
controls = importlib.util.module_from_spec(spec)
spec.loader.exec_module(controls)
state = controls.state

def main():
    output = Path(os.environ.get('SCORIA_TYPOGRAPHY_OUTPUT', ROOT/'rust/visual/native/message-typography'))
    output.mkdir(parents=True, exist_ok=True)
    source = state.read(ROOT/'rust/visual/message-typography-original/report.json')
    report = {'checks': [], 'error': None, 'fixture': source['fixture'], 'scope': 'Transcript typography; layout and action-row differences remain visible.'}
    binary = Path(os.environ.get('SCORIA_TYPOGRAPHY_BINARY', ROOT/'rust/app/target/debug/scoria'))
    try:
        with state.capture.NativeCapture(binary, output, software=True) as ui:
            report['binary_sha256'] = ui.binary_sha256
            home = ui.temporary/'home'
            home.mkdir()
            for key in ['HOME','USERPROFILE','APPDATA','LOCALAPPDATA','XDG_CONFIG_HOME','XDG_DATA_HOME']:
                ui.env[key] = str(home)
            for theme in ['basalt','dark','light']:
                profile = ui.temporary/theme
                store = profile/'store'
                (store/'chats').mkdir(parents=True)
                chat = 'typography-fixture'
                messages = [{'role':'user','text':source['fixture']['user'],'content':source['fixture']['user']},{'role':'assistant','text':source['fixture']['assistant'],'content':source['fixture']['assistant'],'steps':[{'role':'assistant','content':source['fixture']['assistant']}]}]
                (store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':chat,'title':'Transcript typography','folder':str(ui.temporary/'workspace'),'created':0,'updated':0}],'folders':[],'home':{'collapsed':False}}))
                path = store/f'chats/{chat}.json'
                path.write_text(json.dumps({'version':1,'messages':messages,'tokens':0}))
                before = path.read_bytes()
                for name in ['awake','notify']:
                    (profile/(name+'.json')).write_text('{"on":false}')
                f = state.Flow(ui,report,theme)
                f.process,f.window,f.log,f.profile = ui.open(theme,'empty',profile)
                try:
                    controls.open_saved_chat(f,chat)
                    f.expect_text('Owned user text', 'Original user message is visible')
                    f.expect_text('Heading one', 'Actual assistant heading is rendered')
                    f.expect_text('Owned assistant paragraph', 'Actual assistant paragraph is rendered')
                    f.check('Reading the transcript preserves its stored messages',path.read_bytes()==before)
                    f.shot('transcript')
                    f.keys('ctrl+q')
                    f.process.wait(timeout=15)
                    f.check('Owned rendering window quits cleanly',f.process.returncode==0)
                finally:
                    f.close()
    except BaseException as error:
        report['error'] = repr(error)
        raise
    finally:
        (output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__ == '__main__':
    main()
