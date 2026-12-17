#!/usr/bin/env python3
"""Native saved rich notes, interactive checks, preserved HTML and protected saves."""
import argparse
import importlib.util
import json
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('rich_notes_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
HTML='<h1>Native rich note</h1><p>Review <b>bold</b>, <i>italic</i>, <u>underlined</u> and <mark data-tone="pink">coloured words</mark>.</p><h2>Approved checklist</h2><ul class="notepad-checks"><li>Keep <b>exact names</b></li><li data-done="true">Already reviewed</li></ul><pre>let exact = "🦀";</pre><blockquote><p>Quoted context stays.</p></blockquote>'
TEXT='Native rich note\nReview bold, italic, underlined and coloured words.\nApproved checklist\n[ ] Keep exact names\n[x] Already reviewed\nlet exact = "🦀";\nQuoted context stays.'


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--probe',action='store_true');args=parser.parse_args()
    output=ROOT/'rust/visual/native/notes-rich-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None,'probe':args.probe}
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            f=state.Flow(ui,report,'rich-notes').start('conversation');profile=f.profile
            try:
                f.click(180,26);f.close()
                chat=state.read(profile/'store/index.json')['chats'][0]['id']
                path=profile/'store/notes'/f'{chat}.json';path.parent.mkdir(parents=True,exist_ok=True)
                original={'items':[{'id':'n1','text':TEXT,'html':HTML,'by':'user','at':1797379200000}],'next':2,'version':1};path.write_text(json.dumps(original))
                f.start('empty',profile);f.click(120,260);f.click(328,32);f.shot('rich-gallery')
                f.click(400,125);f.expect_text('Approved checklist','Saved HTML opens as a native formatted page')
                f.shot('rich-page')
                if args.probe:return
                f.check('Opening a rich note preserves its original HTML and text',state.read(path)==original)
                f.click(329,195)
                state.wait(lambda:'[x] Keep exact names' in state.read(path)['items'][0]['text'],'Native checklist did not persist')
                saved=state.read(path)['items'][0]
                f.check('Checkbox change preserves inline formatting and both checklist items','<b>exact names</b>' in saved['html'] and '<mark data-tone="pink">coloured words</mark>' in saved['html'] and saved['html'].count('data-done="true"')==2)
                f.shot('rich-check-ticked');f.keys('Escape');f.close()
                f.start('empty',profile);f.click(120,260);f.click(328,32);f.click(400,125)
                f.expect_text('Approved checklist','Formatted page and checklist survive process restart')
                f.click(329,195)
                state.wait(lambda:'[ ] Keep exact names' in state.read(path)['items'][0]['text'],'Native checkbox did not untick after restart')
                f.check('Unticking restores the original source HTML',state.read(path)['items'][0]['html']==HTML)
                controls.click_word(f,'Edit',min_x=300)
                f.expect_text('Text edits remove formatting','Entering the plain editor explains its formatting consequence')
                f.check('Entering the plain editor without typing preserves HTML',state.read(path)['items'][0]['html']==HTML)
                f.keys('ctrl+a');f.text('Plain edited note')
                state.wait(lambda:state.read(path)['items'][0]['text']=='Plain edited note','Plain edit did not save')
                f.check('Actual plain-text edits remove obsolete rich markup','html' not in state.read(path)['items'][0])
            finally:f.close()
            fixture_file=ui.temporary/'rich-note-public-crypto.json'
            original_crypto=state.original_crypto(ui);lock_source=ROOT/'src/chat/chat-lock.js'
            state.capture.run(['node',str(original_crypto),str(lock_source),'seed',str(fixture_file)],ui.env)
            fixture=state.read(fixture_file)
            sealed_notes=ui.temporary/'rich-note-to-seal.json';sealed_notes.write_text(json.dumps(original))
            sealing=ui.temporary/'seal-rich-note.cjs'
            sealing.write_text("""const fs=require('node:fs'),vm=require('node:vm'),{webcrypto}=require('node:crypto');
(async()=>{const scope={window:{},crypto:webcrypto,TextEncoder,TextDecoder,btoa,atob};vm.runInNewContext(fs.readFileSync(process.argv[2],'utf8'),scope);
const fixture=JSON.parse(fs.readFileSync(process.argv[3],'utf8')),body=JSON.parse(fs.readFileSync(process.argv[4],'utf8')),c=scope.window.ChatLock,key=await c.derive(fixture.password,fixture.lock.salt,fixture.lock.iterations);
console.log(JSON.stringify({version:1,sealed:await c.seal(key,body)}));})().catch(error=>{console.error(error);process.exitCode=1});""")
            encrypted=json.loads(state.capture.run(['node',str(sealing),str(lock_source),str(fixture_file),str(sealed_notes)],ui.env).stdout)
            protected=ui.temporary/'protected-rich-note-profile';(protected/'store/chats').mkdir(parents=True);(protected/'store/notes').mkdir()
            chat_id='protected-rich-note'
            (protected/'store/index.json').write_text(json.dumps({'version':1,'folders':[],'chats':[{'id':chat_id,'title':'Protected chat','folder':'','created':0,'updated':0,'lock':fixture['lock']}],'home':{'collapsed':False}}))
            (protected/f'store/chats/{chat_id}.json').write_text(json.dumps(fixture['chat']))
            protected_path=protected/f'store/notes/{chat_id}.json';protected_path.write_text(json.dumps(encrypted))
            decrypt=lambda:json.loads(state.capture.run(['node',str(original_crypto),str(lock_source),'open',str(fixture_file),str(protected_path)],ui.env).stdout)
            g=state.Flow(ui,report,'protected-rich-notes').start('empty',protected)
            try:
                g.click(120,260);g.replace(600,435,fixture['password']);g.keys('Return')
                g.expect_text('Private ASCII chat','Original protected conversation unlocks before opening rich notes')
                g.click(328,32);g.click(400,125)
                g.expect_text('Approved checklist','Original encrypted rich note renders through native decryption')
                g.click(329,195)
                state.wait(lambda:'[x] Keep exact names' in decrypt()['items'][0]['text'],'Protected rich checkbox did not persist')
                g.check('Native checklist saves retain sealed storage and original WebCrypto compatibility','sealed' in state.read(protected_path) and '<b>exact names</b>' in decrypt()['items'][0]['html'])
                g.check('Protected rich HTML and text are absent from on-disk clear bytes',b'Native rich note' not in protected_path.read_bytes() and b'Approved checklist' not in protected_path.read_bytes())
                g.shot('encrypted-check-ticked');g.close();g.start('empty',protected);g.click(120,260)
                g.expect_text('Unlock chat','Restart drops the protected rich-note unlock key')
            finally:g.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
