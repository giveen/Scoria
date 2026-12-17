#!/usr/bin/env python3
"""Physical native Notes shelf modes, ordering, selection and restart, using an owned profile."""
import importlib.util
import json
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('notes_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
ITEMS=[
    {'id':'n1','text':'Pinned followup\nKeep the approved scope','pinned':True,'at':1797379200000,'by':'user'},
    {'id':'n2','text':'Older completed\nAlready reviewed','done':True,'at':1797379201000,'by':'user'},
    {'id':'n3','text':'Latest draft\nCompare the native screens','at':1797379202000,'by':'user'},
]


def main():
    output=ROOT/'rust/visual/native/notes-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            f=state.Flow(ui,report,'notes').start('conversation');profile=f.profile
            try:
                f.click(328,32)
                f.expect_text('No notes yet','The native shelf shows the original empty heading')
                f.expect_text('acts on them without asking','The native shelf shows the original notes explanation')
                f.shot('empty')
                f.click(1000,600);f.click(180,26);f.close()
                chat=state.read(profile/'store/index.json')['chats'][0]['id']
                path=profile/'store/notes'/f'{chat}.json';path.parent.mkdir(parents=True,exist_ok=True)
                original={'items':ITEMS,'next':4,'version':1};path.write_text(json.dumps(original))
                f.start('empty',profile);f.click(120,260);f.click(328,32)
                f.expect_text('Pinned followup','Gallery renders stored per-chat notes')
                first=controls.click_word(f,'Pinned',min_x=300)
                f.expect_text('Keep the approved scope','Selecting a gallery card opens that note')
                f.click(348,41);f.shot('gallery')
                f.click(729,41)
                state.wait(lambda:state.read(profile/'store/native-preferences.json',{}).get('notesLayout')=='list','List preference did not persist')
                f.shot('list')
                pinned=controls.click_word(f,'Pinned',min_x=300);f.click(348,41)
                latest=controls.click_word(f,'Latest',min_x=300);f.click(348,41)
                older=controls.click_word(f,'Older',min_x=300);f.click(348,41)
                f.check('List ordering keeps pinned notes first, then newest notes',pinned[1]<latest[1]<older[1])
                f.check('Switching modes and opening cards preserves note contents',state.read(path)==original)
                f.close();f.start('empty',profile);f.click(120,260);f.click(328,32)
                f.expect_text('Already reviewed','Persisted list layout renders its second-line previews after restart')
                f.shot('list-restart')
                f.click(763,41);f.keys('space')
                f.check('Keyboard activation preserves gallery selection without a duplicate toggle',state.read(profile/'store/native-preferences.json')['notesLayout']=='grid')
                state.capture.run(['xdotool','windowsize',f.window,'520','600'],ui.env)
                ui.expected_size=(520,600)
                f.keys('Escape');f.click(328,32)
                f.expect_text('Pinned followup','Notes remain readable after narrowing the window')
                f.shot('narrow-gallery')
                f.check('Shelf navigation preserves original JSON and its item identifiers',state.read(path)==original)
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
