#!/usr/bin/env python3
"""Actual account card against guarded, private ACP executables and profiles."""
import importlib.util,json,os,time,threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('agy_card_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
def await_paint(flow):
    def painted():
        try:return 'Antigravity'in flow.ocr('wait')
        except RuntimeError as error:
            if 'window is blank'not in str(error):raise
            return False
    state.wait(painted,'The account card never painted its actual title')
def close(flow):
    if flow.process and flow.process.poll()is None:
        try:
            flow.keys('ctrl+q');state.wait(lambda:flow.process.poll()is not None,'Owned app did not quit',timeout=4)
        except BaseException:pass
    flow.close()
def color_box(path,color,rectangle):
    with Image.open(path)as image:
        image=image.convert('RGB');points=[]
        for y in range(rectangle[1],rectangle[3]):
            for x in range(rectangle[0],rectangle[2]):
                if max(abs(a-b)for a,b in zip(image.getpixel((x,y)),color))<=4:points.append((x,y))
    return None if not points else[min(x for x,y in points),min(y for x,y in points),max(x for x,y in points)+1,max(y for x,y in points)+1]
def key_band(path):
    with Image.open(path)as image:
        image=image.convert('RGB');runs=[];start=None
        for y in range(330,520):
            match=image.getpixel((830,y))==(29,36,43)
            if match and start is None:start=y
            if not match and start is not None:
                if y-start>=25:runs.append([start,y])
                start=None
    assert len(runs)==1,runs
    return runs[0]
def main():
    output=Path(os.environ.get('SCORIA_AGY_CARD_OUTPUT',ROOT/'rust/visual/native/antigravity-card-smoke'));output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
    binary=Path(os.environ.get('SCORIA_AGY_BINARY',ROOT/'rust/app/target/debug/scoria'))
    class Peer(BaseHTTPRequestHandler):
        def log_message(self,*args):pass
        def do_GET(self):
            body=b'{"data":[{"id":"owned-other-card","context_length":128000}]}'
            self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
    peer=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=peer.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(binary,output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256
            cli=ui.temporary/'agy';cli.write_bytes((ROOT/'rust/app/tests/support/antigravity_fixture.py').read_bytes());cli.chmod(0o700)
            report['fixture_address']=str(cli)
            assert cli.is_absolute()and cli.is_file()and not cli.is_symlink()and cli.resolve().is_relative_to(ui.temporary.resolve())and os.access(cli,os.X_OK)
            options=cli.with_suffix('.config.json')
            def configure(**value):options.write_text(json.dumps({'context':128000,'tier':{'name':'Owned tier'},**value}))
            configure()
            records=lambda:[json.loads(line)for line in cli.with_suffix('.log.jsonl').read_text().splitlines()]if cli.with_suffix('.log.jsonl').exists()else[]
            profile=ui.temporary/'agy-card';store=profile/'store';(store/'providers').mkdir(parents=True)
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            prefs=store/'native-preferences.json';prefs.write_text(json.dumps({'provider':'antigravity','model':'antigravity:fixture-model'}));preferences=prefs.read_bytes()
            config={'id':'antigravity','name':'Antigravity','base_url':str(cli),'kind':'acp','model':'fixture-model','opaqueProviderMetadata':{'keep':True}}
            provider=store/'providers/antigravity.json';provider.write_text(json.dumps(config))
            (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Custom provider','base_url':f'http://127.0.0.1:{peer.server_port}','model':'owned-other-card','kind':'openai'}))
            saved=json.loads(provider.read_text());assert all(isinstance(saved[key],str)for key in ['id','name','base_url','kind','model']);assert Path(saved['base_url']).samefile(cli)
            f=state.Flow(ui,report,'antigravity-card').start('provider-antigravity',profile)
            await_paint(f)
            def click(word):
                if word in ['Connect','Disconnect']:
                    _,y=controls.word_point(f,'Antigravity',min_x=430,max_x=480);f.click(950,y+6)
                elif word=='Sign':controls.click_word(f,'with',min_x=850)
                else:controls.click_word(f,word,min_x=700)
            def key(value):
                _,y=controls.word_point(f,'with',min_x=850);f.click(750,y);f.keys('ctrl+a');f.text(value)if value else f.keys('BackSpace')
            def back():
                for word in ['Allservices','All','<All']:
                    try:controls.click_word(f,word,min_x=430,max_x=600);return
                    except AssertionError:pass
                raise AssertionError('The observed All services button is not visible')
            try:
                f.shot('idle');f.check('Disabled account never probes the CLI on startup or card open',not records())
                idle_band=key_band(output/'gpui-state-antigravity-card-idle.png')
                text=f.ocr('source-controls');f.check('Card exposes Source controls without generic model/save or invented OAuth sign-ins',all(word not in text for word in ['Refresh account','Refresh models','personal Google','business Google','Agent Platform','Model name','Check connection']))
                configure(notLoggedIn=True);click('Connect');f.expect_text('not signed in','Connect uses the Source translated CLI sign-in explanation');f.check('A refused connection cannot persist the opt-in flag',not state.read(store/'native-antigravity.json',{}).get('enabled'));f.shot('refused')
                error_box=color_box(output/'gpui-state-antigravity-card-refused.png',(217,58,91),(590,400,998,530));f.check('Refusal uses the Source danger color in its right-aligned status column',error_box is not None and error_box[0]>=718 and error_box[2]<=983);report['error_pixels']=error_box
                key('owned-rejected-key');f.shot('key-masked');configure(notLoggedIn=True,authError=True);click('Sign');f.expect_text('Authentication refused','An authentication refusal is shown after the owned authenticate response');f.check('Transient rejected key is cleared and absent from profile files',all('owned-rejected-key'not in file.read_text()for file in profile.rglob('*.json'))and'owned-rejected-key'not in f.ocr('key-cleared'));f.shot('key-rejected')
                key('owned-success-key');configure(notLoggedIn=True);click('Sign');f.expect_text('Connected via agy','A Gemini key authenticates once through the official ACP method');state.wait(lambda:bool(state.read(store/'native-models.json',[])),'Key connection did not refresh model catalogue');f.expect_text('Owned tier','Connected card displays the CLI tier');f.check('Successful key connection enables only Scoria opt-in',state.read(store/'native-antigravity.json')['enabled']is True);f.shot('key-connected')
                f.check('Connected model count uses the Source success color',color_box(output/'gpui-state-antigravity-card-key-connected.png',(163,184,75),(600,290,850,323))is not None)
                auth=[row for row in records()if row.get('method')=='authenticate'];f.check('Only the Source Gemini method is offered and the exact transient key reaches agy',len(auth)==2 and all(row['params']['methodId']=='gemini-api-key'for row in auth)and auth[-1]['params']['_meta']['apiKey']=='owned-success-key')
                f.check('Neither transient key is persisted or displayed after authentication',all('owned-success-key'not in file.read_text()and'owned-rejected-key'not in file.read_text()for file in profile.rglob('*.json'))and'owned-success-key'not in f.ocr('success-key-cleared'))
                models=(store/'native-models.json').read_bytes();click('Disconnect');f.expect_text('Not connected','Disconnect removes active availability');state.wait(lambda:all(not Path('/proc',str(row['pid'])).exists()for row in records()if'pid'in row),'Disconnect did not reap its owned process');f.check('Disconnect preserves CLI credentials, cached models and requested global model',state.read(store/'native-antigravity.json')['enabled']is False and(store/'native-models.json').read_bytes()==models and prefs.read_bytes()==preferences);f.shot('disconnected')
                configure();click('Connect');f.expect_text('Connected via agy','Connect checks the CLI sign-in without initiating login');f.check('Connect does not invent authenticate/logout requests',len([row for row in records()if row.get('method')=='authenticate'])==2 and not any('logout'in row.get('method','')for row in records()));f.shot('connected')
                click('Disconnect');state.wait(lambda:state.read(store/'native-antigravity.json')['enabled']is False,'Disconnect did not clear app opt-in before delayed-login regression')
                configure(authDelayMs=20000);key('owned-delayed-key');click('Sign');f.expect_text('Checking Antigravity','The transient key login can remain pending while navigating');f.shot('waiting')
                waiting_band=key_band(output/'gpui-state-antigravity-card-waiting.png');f.check('Waiting retains the exact idle key-row position',waiting_band==idle_band);report['key_row_bands']={'idle':idle_band,'waiting':waiting_band}
                back();controls.click_word(f,'Custom',min_x=430)
                _,other_y=controls.word_point(f,'key',min_x=430,max_x=700);f.click(820,other_y+6);f.text('owned-other-provider-key')
                _,other_y=controls.word_point(f,'key',min_x=430,max_x=700);f.click(980,other_y+6)
                f.expect_text('owned-other-provider-key','The independent owned-loopback provider key is editable during AGY login')
                f.check('The other key is edited before the pending account result is applied',state.read(store/'native-antigravity.json')['enabled']is False)
                state.wait(lambda:state.read(store/'native-antigravity.json')['enabled']is True,'Delayed login was not applied by the native UI',timeout=30)
                f.check('The navigation assertion waits for native account completion, not just a CLI reply',any('authFinished'in row for row in records()))
                f.expect_text('owned-other-provider-key','A hidden AGY completion cannot clear another provider key');f.shot('other-key-survives')
                f.check('The dedicated transient key never reaches profile/provider persistence while hidden',all('owned-delayed-key'not in file.read_text()for file in profile.rglob('*.json')))
                back();controls.click_word(f,'Antigravity',min_x=430);f.expect_text('Connected via agy','Returning to AGY shows the completed account state');configure()
                # Address editing is the original 400ms debounce, without saving
                # the active chat model or ever persisting the transient key.
                configure(stallMethod='session/new');before=len([row for row in records()if row.get('method')=='session/new'])
                f.scroll('down',6)
                def address(value):
                    _,y=controls.word_point(f,'path',min_x=430,max_x=700);f.click(840,y+6);f.keys('ctrl+a');f.text(str(value))
                address(cli);state.wait(lambda:len([row for row in records()if row.get('method')=='session/new'])>before,'Enabled address edit did not re-probe');f.scroll('up',6);f.expect_text('Connected via agy','Passive address rechecks retain the Source account presentation');f.shot('address-probe-pending')
                old_pid=[row['pid']for row in records()if row.get('spawn')==['acp']][-1]
                replacement=ui.temporary/'agy-next';replacement.write_bytes(cli.read_bytes());replacement.chmod(0o700);replacement.with_suffix('.config.json').write_text(json.dumps({'context':128000,'tier':{'name':'New owned tier'}}))
                assert replacement.resolve().is_relative_to(ui.temporary.resolve())and os.access(replacement,os.X_OK)
                f.scroll('down',6);address(replacement);f.scroll('up',6);f.expect_text('New owned tier','Debounced address change accepts only the new owned CLI result');state.wait(lambda:not Path('/proc',str(old_pid)).exists(),'Address change did not reap previous owned CLI');f.check('Address editing cancels a stale account probe and reaps its owned generation',state.read(provider)['base_url']==str(replacement));f.shot('address-replaced')
                f.check('Card changes preserve opaque provider metadata and global preferred choice',state.read(provider)['opaqueProviderMetadata']=={'keep':True}and prefs.read_bytes()==preferences)
                f.keys('ctrl+q');state.wait(lambda:f.process.poll()is not None,'Account card Ctrl+Q did not exit');state.wait(lambda:all(not Path('/proc',str(row['pid'])).exists()for row in records()if'pid'in row),'Quit left an owned ACP process');f.check('Physical quit reaps the owned warm account process',True)
            finally:close(f)
            before=len(records());f=state.Flow(ui,report,'antigravity-card-reopen').start('provider-antigravity',profile)
            await_paint(f)
            try:
                state.wait(lambda:len(records())>before,'Persisted enabled account did not re-probe on startup');f.expect_text('Connected via agy','Enabled account reconnects from persisted app opt-in');f.shot('reopened');f.check('Enabled startup probes only the explicitly owned fixture path',all(row.get('spawn')==['acp']for row in records()if'spawn'in row))
            finally:close(f)
            malformed=ui.temporary/'malformed';(malformed/'store/providers').mkdir(parents=True);(malformed/'store/native-antigravity.json').write_text('{"enabled":true}');(malformed/'store/providers/antigravity.json').write_text('{"id":"antigravity"}')
            before=len(records());f=state.Flow(ui,report,'antigravity-malformed').start('provider-antigravity',malformed)
            await_paint(f)
            try:
                f.expect_text('was not found','Malformed configured provider fails closed before default CLI discovery');time.sleep(.6);f.check('Malformed configuration cannot launch the fixture or installed CLI',len(records())==before);f.shot('malformed-guard')
            finally:close(f)
    except BaseException as error:report['error']=repr(error);raise
    finally:
        peer.shutdown();peer.server_close();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
