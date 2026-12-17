#!/usr/bin/env python3
"""Real native save dialogs -> Markdown/HTML/PDF exports, cancellation and unchanged chat data."""
import importlib.util
import json
import os
import shutil
import subprocess
import time
from pathlib import Path

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('export_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state
spec=importlib.util.spec_from_file_location('export_portals',Path(__file__).with_name('smoke-native-attachments.py'))
portals=importlib.util.module_from_spec(spec);spec.loader.exec_module(portals)
MESSAGES=[
    {'role':'user','text':'EXPORT_USER_SENTINEL: Preserve <tags> & names.','content':'EXPORT_USER_SENTINEL: Preserve <tags> & names.','attachments':[{'name':'original.txt','kind':'file'}]},
    {'role':'assistant','text':'Reading selected file','content':'Reading selected file','tool_calls':[{'id':'export-read','function':{'name':'read_file','arguments':'{}'}}],'native':[{'signature':'NATIVE_BLOCK_MUST_REMAIN'}]},
    {'role':'tool','tool_call_id':'export-read','name':'read_file','content':'PRIVATE_RAW_TOOL_NOT_EXPORTED'},
    {'role':'assistant','text':'EXPORT_ASSISTANT_SENTINEL: Final answer.','content':'EXPORT_ASSISTANT_SENTINEL: Final answer.'},
    {'role':'compact','summary':'PRIVATE_SUMMARY_NOT_EXPORTED','resume':True,'count':2},
    {'role':'assistant','text':'Continued after summary.','content':'Continued after summary.'},
]
MESSAGE_MD='## Scoria\n\nReading selected file\n_→ read_file_\nEXPORT_ASSISTANT_SENTINEL: Final answer.\n'
CHAT_MD='# Planning a native workspace\n\n## You\n\nEXPORT_USER_SENTINEL: Preserve <tags> & names.\n\n'+MESSAGE_MD+'\n_Earlier messages compacted_\n\n## Scoria\n\nContinued after summary.\n'


def save_dialog(ui,path=None,shot='native-save-dialog'):
    found=''
    def locate():
        nonlocal found
        result=state.capture.run(['xdotool','search','--onlyvisible','--name','^Save File$'],ui.env,check=False)
        if result.returncode==0 and result.stdout.strip():found=result.stdout.strip().splitlines()[-1];return True
        return False
    state.wait(locate,'Real GTK save dialog did not open')
    time.sleep(.6)
    state.capture.run(['import','-window','root',str(ui.output/f'{shot}.png')],ui.env)
    state.capture.run(['xdotool','windowfocus','--sync',found],ui.env)
    if path:
        state.capture.run(['xdotool','key','--clearmodifiers','ctrl+l'],ui.env)
        state.capture.run(['xdotool','key','--clearmodifiers','ctrl+a'],ui.env)
        state.capture.run(['xdotool','type','--clearmodifiers','--delay','2',str(path)],ui.env)
        time.sleep(.3)
        state.capture.run(['import','-window','root',str(ui.output/f'{shot}-destination.png')],ui.env)
        state.capture.run(['xdotool','key','--clearmodifiers','Return'],ui.env)
    else:state.capture.run(['xdotool','key','--clearmodifiers','Escape'],ui.env)
    state.wait(lambda:not locate(),'Native save dialog did not close')


def protected_exports(ui,report,exports):
    fixture_file=ui.output/'public-original-webcrypto-fixture.json'
    script=state.original_crypto(ui)
    state.capture.run(['node',str(script),str(ROOT/'src/chat/chat-lock.js'),'seed',str(fixture_file)],ui.env)
    fixture=state.read(fixture_file)
    profile=ui.temporary/'protected-exports';(profile/'store/chats').mkdir(parents=True)
    workspace=ui.temporary/'protected-export-workspace';workspace.mkdir()
    chat='protected-export-fixture'
    (profile/'store/index.json').write_text(json.dumps({'version':1,'folders':[],'chats':[{'id':chat,'title':'Protected chat','folder':str(workspace),'created':0,'updated':0,'lock':fixture['lock']}],'home':{'collapsed':False}}))
    path=profile/f'store/chats/{chat}.json';path.write_text(json.dumps(fixture['chat']));before=path.read_bytes()
    f=state.Flow(ui,report,'protected-exports').start('empty',profile)
    try:
        controls.open_saved_chat(f,chat);f.expect_text('Unlock chat','Locked export fixture requires its original password')
        observed=f.ocr('locked-no-export-controls')
        f.check('Locked chat exposes no message download or transcript export controls','Export as' not in observed and 'Original protected body' not in observed)
        f.replace(600,435,fixture['password']);f.keys('Return')
        f.expect_text('Private ASCII chat','Original WebCrypto fixture unlocks before explicit export')
        controls.open_chat_menu(f,chat,row_word='Private');controls.click_word(f,'Markdown',min_x=300)
        destination=exports/'protected.md';save_dialog(ui,destination,'protected-md-save-dialog')
        state.wait(destination.exists,'Unlocked protected Markdown export was not created')
        f.check('Explicit unlocked export contains the decrypted title and body',destination.read_text()=='# Private ASCII chat\n\n## You\n\nOriginal protected body\n')
        f.check('Protected export leaves original ciphertext unchanged and no plaintext in its store',path.read_bytes()==before and all(b'Original protected body' not in file.read_bytes() for file in (profile/'store').rglob('*.json')))
        controls.open_chat_menu(f,chat,row_word='Private');controls.click_word(f,'PDF',min_x=300);save_dialog(ui,None,'protected-cancelled-save-dialog')
        f.check('Cancelled protected PDF export creates no extra clear-text file or print profile',set(file.name for file in exports.iterdir())=={'message.md','chat.md','chat.html','chat.pdf','protected.md'} and not list(Path(ui.env['TMPDIR']).glob('scoria-export-*')))
    finally:f.close()


def main():
    output=Path(os.environ.get('SCORIA_MENU_OUTPUT',ROOT/'rust/visual/native/message-export-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None}
    try:
        with state.capture.NativeCapture(Path(os.environ.get('SCORIA_MENU_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            home=ui.temporary/'home';(home/'Downloads').mkdir(parents=True)
            ui.env['HOME']=str(home);ui.env['XDG_CACHE_HOME']=str(ui.temporary/'cache');Path(ui.env['XDG_CACHE_HOME']).mkdir()
            ui.env['TMPDIR']=str(ui.temporary/'tmp');Path(ui.env['TMPDIR']).mkdir()
            portal=portals.Smoke(ui,report);portal.isolate_portals()
            f=state.Flow(ui,report,'exports').start('conversation');profile=f.profile
            try:
                f.click(180,26);f.close();chat=state.read(profile/'store/index.json')['chats'][0]['id']
                path=profile/f'store/chats/{chat}.json';body=state.read(path);body['messages']=MESSAGES;path.write_text(json.dumps(body));before=path.read_bytes()
                exports=ui.temporary/'exports';exports.mkdir()
                f.start('empty',profile);controls.open_saved_chat(f,chat);f.shot('conversation-download-controls')
                controls.click_word(f,'Copy',min_x=300);f.keys('Tab','Return')
                message=exports/'message.md';save_dialog(ui,message,'message-md-save-dialog')
                state.wait(message.exists,'Selected message export was not created')
                f.check('Message download uses the complete original assistant-part transcript',message.read_text()==MESSAGE_MD)
                for label,suffix in [('Markdown','md'),('HTML','html'),('PDF','pdf')]:
                    controls.open_chat_menu(f,chat);f.shot('chat-export-menu');controls.click_word(f,label,min_x=300)
                    destination=exports/f'chat.{suffix}';save_dialog(ui,destination,f'chat-{suffix}-save-dialog')
                    state.wait(destination.exists,f'Whole-chat {label} export was not created',timeout=30)
                    if suffix=='md':f.check('Whole-chat Markdown preserves source labels, tool names and compaction markers',destination.read_text()==CHAT_MD)
                    elif suffix=='html':
                        html=destination.read_text();f.check('Whole-chat HTML escapes user markup and preserves original document structure','<h1>Planning a native workspace</h1>' in html and 'Preserve &lt;tags&gt; &amp; names.' in html and 'PRIVATE_' not in html)
                    else:
                        data=destination.read_bytes();text=subprocess.run(['pdftotext',str(destination),'-'],text=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout
                        f.check('Whole-chat PDF uses a real owned Chromium print and contains the transcript',data.startswith(b'%PDF-') and 'EXPORT_USER_SENTINEL' in text and 'EXPORT_ASSISTANT_SENTINEL' in text and 'PRIVATE_' not in text)
                names=set(file.name for file in exports.iterdir());scratch=set(Path(ui.env['TMPDIR']).glob('scoria-export-*'))
                controls.open_chat_menu(f,chat);controls.click_word(f,'PDF',min_x=300);save_dialog(ui,None,'cancelled-pdf-save-dialog');time.sleep(.3)
                f.check('Cancelling a native PDF picker creates neither output nor a print profile',names==set(file.name for file in exports.iterdir()) and scratch==set(Path(ui.env['TMPDIR']).glob('scoria-export-*')))
                f.check('All export operations leave the original chat, attachments and native blocks unchanged',path.read_bytes()==before)
                f.check('Completed exports leave no temporary clear-text files or private Chrome profile',not list(exports.glob('.scoria-export-*.tmp')) and not list(Path(ui.env['TMPDIR']).glob('scoria-export-*')))
                f.shot('exports-completed')
                f.close();protected_exports(ui,report,exports)
                artifacts=output/'exports';artifacts.mkdir(exist_ok=True)
                for file in exports.iterdir():shutil.copy2(file,artifacts/file.name)
            finally:
                f.close()
                for child in portal.children:portals.terminate(child)
                for log in portal.logs:log.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
