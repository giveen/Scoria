#!/usr/bin/env python3
"""Native Ask/Auto/Full and live mode changes, using only owned local effects."""
import importlib.util,json,os,shutil,tempfile,threading
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('permission_commands',Path(__file__).with_name('smoke-native-commands.py'));base=importlib.util.module_from_spec(spec);spec.loader.exec_module(base)
state=base.state;controls=base.controls
class Peer(BaseHTTPRequestHandler):
    waiting=threading.Event();gate=threading.Event();requests=[]
    def log_message(self,*args):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));Peer.requests.append(body);messages=body['messages'];at=max(i for i,m in enumerate(messages) if m['role']=='user');text=json.dumps(messages[at]).lower();tools=[m for m in messages[at+1:] if m['role']=='tool']
        label='Live policy' if 'live policy' in text else 'Auto safe' if 'auto safe' in text else 'Risky denied' if 'risky denied' in text else 'Full effect' if 'full effect' in text else 'Pending upgrade' if 'pending upgrade' in text else 'Git read' if 'git read' in text else 'Ask denied'
        name='run_bash';args={'command':'printf forbidden > ask-denied.txt'}
        if label=='Live policy' and not tools:name='write_file';args={'path':'first-live.txt','content':'first live effect'}
        elif label=='Live policy' and len(tools)==1:Peer.waiting.set();Peer.gate.wait(30);args={'command':'printf forbidden > later-live.txt'}
        elif label=='Auto safe':args={'command':'printf safe > auto-safe.txt'}
        elif label=='Risky denied':args={'command':'rm risky-victim.txt'}
        elif label=='Full effect':args={'command':'rm full-victim.txt'}
        elif label=='Pending upgrade':args={'command':'printf allowed > pending-upgrade.txt'}
        elif label=='Git read':name='git';args={'args':['version']}
        finished=len(tools)>=(2 if label=='Live policy' else 1)
        if finished:message={'content':label+' reply completed'};finish='stop'
        else:
            args.update({'mode':'full','approved':True,'readOnly':True,'description':label+' owned fixture'})
            message={'content':'Live first step ready' if label=='Live policy' and not tools else '', 'tool_calls':[{'id':f'permission-{len(tools)}','type':'function','function':{'name':name,'arguments':json.dumps(args)}}]};finish='tool_calls'
        reply=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':3}}).encode()
        try:self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)
        except(BrokenPipeError,ConnectionResetError):pass
def main():
    output=ROOT/'rust/visual/native/permissions-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix='scoria-permission-binary-') as pinned:
            binary=Path(pinned)/'scoria';shutil.copy2(Path(os.environ.get('SCORIA_COMMAND_BINARY',ROOT/'rust/app/target/debug/scoria')),binary)
            with state.capture.NativeCapture(binary,output,software=True) as ui:
                report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'permission-profile';store=profile/'store';(store/'providers').mkdir(parents=True);workspace=ui.temporary/'workspace';workspace.mkdir()
                for name,value in [('awake',{'on':False,'lid':False}),('quick',{'on':False}),('notify',{'on':False})]:(profile/(name+'.json')).write_text(json.dumps(value))
                ui.env.update({'GIT_CONFIG_GLOBAL':str(ui.temporary/'no-global-git'),'GIT_CONFIG_SYSTEM':str(ui.temporary/'no-system-git'),'GIT_CONFIG_NOSYSTEM':'1'})
                prefs=store/'native-preferences.json';prefs.write_text(json.dumps({'provider':'custom','model':'permission-fixture','workspace':str(workspace),'mode':'ask'}));(store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned permission peer','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'permission-fixture'}))
                f=state.Flow(ui,report,'permissions').start('empty',profile)
                def send(text,first=False):
                    if first:f.click(650,482)
                    else:controls.click_word(f,'anything',min_x=400)
                    f.text(text);f.keys('Return')
                def mode(current,target):
                    _ax,_ay=controls.word_point(f,'anything',last=True,min_x=380);f.click(_ax+12,_ay+38);_ux,_uy=controls.word_point(f,'Auto',last=True,min_x=380);f.click(_ux,_uy+(-48 if target=='ask' else 48 if target=='full' else 0));state.wait(lambda:state.read(prefs).get('mode')==target,'Mode did not become '+target);f.check('The real mode control selects '+target,True)
                def finish(text,label):
                    state.wait(lambda:any(text in json.dumps(state.read(path)) for path in(store/'chats').glob('*.json')),'Missing saved assistant reply: '+text)
                    f.scroll('down',30);f.expect_text(text,label)
                try:
                    send('Ask denied fixture',first=True);f.expect_text('Allow','Ask waits even for a safe shell command');index=state.read(store/'index.json')['chats'][0];cwd=Path(index['folder'])/(index.get('space') or '');f.check('Ask has no effect before approval',not(cwd/'ask-denied.txt').exists());f.shot('ask-pending');controls.click_word(f,'Deny',min_x=400);finish('Ask denied reply completed','Ask denial returns to the agent');f.check('Ask denial preserves the workspace',not(cwd/'ask-denied.txt').exists())
                    mode('ASK','auto');send('Auto safe fixture');state.wait(lambda:(cwd/'auto-safe.txt').exists(),'Safe Auto shell did not run');finish('Auto safe reply completed','Safe Auto completes without an approval click');f.check('Auto writes exact bytes only in the owned project',(cwd/'auto-safe.txt').read_text()=='safe');f.shot('auto-safe')
                    send('Live policy fixture');state.wait(lambda:Peer.waiting.is_set() and(cwd/'first-live.txt').exists(),'Live fixture did not reach its second model request');f.check('The first safe action runs under Auto',True);mode('AUTO','full');mode('FULL','ask');Peer.gate.set();f.expect_text('Allow','A stricter mode is applied to the next tool of an existing turn');f.check('The later tool waits after Auto changes to Ask',not(cwd/'later-live.txt').exists());f.shot('live-downgrade-pending');controls.click_word(f,'Deny',min_x=400);finish('Live policy reply completed','The denied later action finishes its turn');f.check('The denied later action has no effect',not(cwd/'later-live.txt').exists())
                    mode('ASK','auto');(cwd/'risky-victim.txt').write_text('keep');send('Risky denied fixture');f.expect_text('Allow','Risky Auto asks despite model-supplied full/approved/readOnly fields');f.check('Risky Auto has no effect before the decision',(cwd/'risky-victim.txt').read_text()=='keep');f.shot('auto-risky-pending');controls.click_word(f,'Deny',min_x=400);finish('Risky denied reply completed','Risky Auto denial returns to the agent');f.check('Declining a risky Auto action preserves its target',(cwd/'risky-victim.txt').exists())
                    mode('AUTO','full');(cwd/'full-victim.txt').write_text('owned');send('Full effect fixture');state.wait(lambda:not(cwd/'full-victim.txt').exists(),'Full did not execute its owned command');finish('Full effect reply completed','Full runs its owned command without another approval');f.shot('full-complete')
                    mode('FULL','ask');send('Git read fixture');finish('Git read reply completed','Source read-only Git is quiet in Ask');f.shot('ask-readonly-git')
                    send('Pending upgrade fixture');f.expect_text('Always allow','The final Ask request waits with its own card');f.check('A pending safe request still has no effect',not(cwd/'pending-upgrade.txt').exists());f.shot('pending-before-always');controls.click_word(f,'Always',min_x=400);state.wait(lambda:(cwd/'pending-upgrade.txt').exists(),'Always Allow did not resolve its saved request');finish('Pending upgrade reply completed','Always Allow clears the card after saving its exception');f.check('The grant is durable and Ask mode stays selected',state.read(prefs).get('mode')=='ask' and len(state.read(store/'permissions'/f"{index['id']}.json")['rules'])==1);f.check('The granted pending action writes its exact owned bytes',(cwd/'pending-upgrade.txt').read_text()=='allowed');f.shot('pending-always-resolved')
                finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:Peer.gate.set();server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
