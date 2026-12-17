#!/usr/bin/env python3
"""Physical selection, formatting, history, Unicode paste and paragraph edits in a native rich note."""
import argparse
import importlib.util
import json
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('rich_note_fixture',Path(__file__).with_name('smoke-native-notes-rich.py'))
rich=importlib.util.module_from_spec(spec);spec.loader.exec_module(rich)
state=rich.state;controls=rich.controls


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--probe',action='store_true');args=parser.parse_args()
    output=ROOT/'rust/visual/native/note-editor-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'probe':args.probe}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            f=state.Flow(ui,report,'note-editor').start('conversation');profile=f.profile
            try:
                f.click(180,26);f.close();chat=state.read(profile/'store/index.json')['chats'][0]['id']
                note_path=profile/f'store/notes/{chat}.json';note_path.parent.mkdir(parents=True,exist_ok=True)
                original={'version':1,'items':[{'id':'n1','html':rich.HTML,'text':rich.TEXT,'by':'user','at':1797379200000}],'next':2};note_path.write_text(json.dumps(original))
                chat_path=profile/f'store/chats/{chat}.json';body=state.read(chat_path)
                body['messages']=[{'role':'user','text':'Copy the Unicode fixture','content':'Copy the Unicode fixture'},{'role':'assistant','text':'🦀火é','content':'🦀火é'}];chat_path.write_text(json.dumps(body))
                f.start('empty',profile);f.click(120,260);controls.click_word(f,'Copy',last=True,min_x=300)
                f.click(328,32);f.click(400,125);controls.click_word(f,'Format',min_x=300)
                f.shot('formatted-input')
                if args.probe:return
                f.check('Entering the formatted editor leaves saved HTML unchanged',state.read(note_path)==original)
                controls.click_word(f,'Keep',min_x=300);f.click(468,106)
                state.wait(lambda:'[x] Keep exact names' in state.read(note_path)['items'][0]['text'],'Tick-current-item control did not persist')
                f.check('The accessible current-item control updates a rich checklist',True)
                f.keys('ctrl+z')
                state.wait(lambda:state.read(note_path)['items'][0]['html']==rich.HTML,'Undo to the initial rich snapshot did not restore saved HTML')
                f.check('Undo to an initial unchanged snapshot persists the original HTML',True)
                f.keys('ctrl+Home',*(['shift+Right']*6));f.click(336,106)
                state.wait(lambda:'<b>Native</b>' in state.read(note_path)['items'][0]['html'],'Selection bold format did not persist')
                f.check('Formatting a selected word preserves its surrounding rich document','<mark data-tone="pink">coloured words</mark>' in state.read(note_path)['items'][0]['html'])
                f.click(366,106)
                state.wait(lambda:'<b><i>Native</i></b>' in state.read(note_path)['items'][0]['html'],'Selection italic did not combine with bold')
                controls.click_word(f,'Format',min_x=300)
                f.keys('ctrl+z')
                state.wait(lambda:'<b>Native</b>' in state.read(note_path)['items'][0]['html'],'Undo did not restore selected rich styles')
                f.check('Reopening Format preserves undo history and the selected formatting',True)
                f.keys('ctrl+shift+z')
                state.wait(lambda:'<b><i>Native</i></b>' in state.read(note_path)['items'][0]['html'],'Redo did not restore combined rich styles')
                f.check('Redo restores the formatted selection',True)
                f.keys('ctrl+u')
                state.wait(lambda:'<b><i><u>Native</u></i></b>' in state.read(note_path)['items'][0]['html'],'Rich underline shortcut did not preserve selection')
                f.check('Native formatting keyboard shortcuts preserve selected style ranges',True)
                f.keys('ctrl+u')
                f.text('Edited')
                state.wait(lambda:'<b><i>Edited</i></b>' in state.read(note_path)['items'][0]['html'],'Typed replacement lost selection formatting')
                f.check('Replacing selected text inherits its inline formatting',True)
                f.keys('ctrl+End','ctrl+v')
                state.wait(lambda:state.read(note_path)['items'][0]['text'].endswith('🦀火é'),'Native Unicode clipboard paste did not persist exactly')
                f.check('Unicode clipboard paste preserves emoji and multibyte characters',True)
                f.keys('BackSpace')
                state.wait(lambda:state.read(note_path)['items'][0]['text'].endswith('🦀火'),'Native multibyte backspace removed the wrong byte range')
                f.keys('BackSpace')
                state.wait(lambda:state.read(note_path)['items'][0]['text'].endswith('🦀'),'Native CJK backspace removed the wrong byte range')
                f.keys('BackSpace')
                state.wait(lambda:not state.read(note_path)['items'][0]['text'].endswith('🦀'),'Native emoji backspace did not remove the complete grapheme')
                f.check('Backspace deletes accented, CJK and emoji graphemes without damaging prior text',True)
                f.keys('ctrl+z','ctrl+z','ctrl+z')
                state.wait(lambda:state.read(note_path)['items'][0]['text'].endswith('🦀火é'),'Unicode deletion history did not restore the original graphemes')
                f.check('Undo restores each deleted Unicode grapheme and its rich context',True)
                f.keys('ctrl+z')
                state.wait(lambda:not state.read(note_path)['items'][0]['text'].endswith('🦀火é'),'Unicode undo did not restore content')
                f.check('Unicode undo retains preceding styles and text','<b><i>Edited</i></b>' in state.read(note_path)['items'][0]['html'])
                f.keys('ctrl+Home','End','Return');f.text('New body paragraph')
                state.wait(lambda:'<p>New body paragraph</p>' in state.read(note_path)['items'][0]['html'],'Enter in a title did not create a body paragraph')
                f.check('Enter after a title creates a body paragraph',True)
                f.keys('shift+Return');f.text('Soft continuation')
                state.wait(lambda:'New body paragraph<br>Soft continuation' in state.read(note_path)['items'][0]['html'],'Shift-Enter did not preserve a soft line break')
                f.check('Shift-Enter keeps a line break inside the same paragraph',True)
                f.shot('edited-formatted-input')
                saved=state.read(note_path);f.keys('Escape');f.close();f.start('empty',profile);f.click(120,260);f.click(328,32);f.click(400,125)
                f.expect_text('New body paragraph','Formatted edits render after process restart')
                f.check('Restart retains all saved rich edits',state.read(note_path)==saved)
                f.shot('restart-rendered-rich-edit')
            finally:f.close()
            crypto=state.original_crypto(ui);source=ROOT/'src/chat/chat-lock.js'
            fixture_file=ui.temporary/'rich-editor-public-crypto.json'
            state.capture.run(['node',str(crypto),str(source),'seed',str(fixture_file)],ui.env);fixture=state.read(fixture_file)
            content=ui.temporary/'rich-editor-note.json';content.write_text(json.dumps(original))
            sealing=ui.temporary/'seal-rich-editor.cjs'
            sealing.write_text("""const fs=require('node:fs'),vm=require('node:vm'),{webcrypto}=require('node:crypto');
(async()=>{const scope={window:{},crypto:webcrypto,TextEncoder,TextDecoder,btoa,atob};vm.runInNewContext(fs.readFileSync(process.argv[2],'utf8'),scope);const c=scope.window.ChatLock,fixture=JSON.parse(fs.readFileSync(process.argv[3],'utf8')),body=JSON.parse(fs.readFileSync(process.argv[4],'utf8')),key=await c.derive(fixture.password,fixture.lock.salt,fixture.lock.iterations);console.log(JSON.stringify({version:1,sealed:await c.seal(key,body)}));})().catch(error=>{console.error(error);process.exitCode=1});""")
            sealed=json.loads(state.capture.run(['node',str(sealing),str(source),str(fixture_file),str(content)],ui.env).stdout)
            protected=ui.temporary/'protected-rich-editor';(protected/'store/chats').mkdir(parents=True);(protected/'store/notes').mkdir()
            chat_id='protected-native-rich-editor'
            (protected/'store/index.json').write_text(json.dumps({'version':1,'folders':[],'chats':[{'id':chat_id,'title':'Protected chat','folder':'','created':0,'updated':0,'lock':fixture['lock']}],'home':{'collapsed':False}}))
            (protected/f'store/chats/{chat_id}.json').write_text(json.dumps(fixture['chat']))
            protected_note=protected/f'store/notes/{chat_id}.json';protected_note.write_text(json.dumps(sealed))
            decrypt=lambda:json.loads(state.capture.run(['node',str(crypto),str(source),'open',str(fixture_file),str(protected_note)],ui.env).stdout)
            g=state.Flow(ui,report,'protected-note-editor').start('empty',protected)
            try:
                g.click(120,260);g.replace(600,435,fixture['password']);g.keys('Return')
                g.expect_text('Private ASCII chat','Original protected conversation unlocks before rich editing')
                g.click(328,32);g.click(400,125);controls.click_word(g,'Format',min_x=300)
                g.keys('ctrl+Home',*(['shift+Right']*6),'ctrl+b')
                state.wait(lambda:'<b>Native</b>' in decrypt()['items'][0]['html'],'Protected rich formatting was not saved compatibly')
                g.check('Original WebCrypto reads native rich formatting saves','sealed' in state.read(protected_note) and '<mark data-tone="pink">coloured words</mark>' in decrypt()['items'][0]['html'])
                g.check('Protected formatted content stays absent from clear on-disk bytes',b'Native rich note' not in protected_note.read_bytes() and b'Approved checklist' not in protected_note.read_bytes())
                g.keys('ctrl+z')
                state.wait(lambda:decrypt()['items'][0]['html']==rich.HTML,'Protected initial-state formatting undo was not persisted')
                g.check('Rich undo restores exact original HTML through encrypted persistence',True)
                g.shot('encrypted-rich-format-undo');g.close();g.start('empty',protected);g.click(120,260)
                g.expect_text('Unlock chat','Process restart drops the formatted-note unlock key')
            finally:g.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
