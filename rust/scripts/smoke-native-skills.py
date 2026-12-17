#!/usr/bin/env python3
"""Real native skill review/discard/install/use, with an isolated skills home and mock model."""
import importlib.util
import json
from pathlib import Path
import threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('native_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

class Peer(BaseHTTPRequestHandler):
    requests=[]
    def log_message(self,*_):pass
    def do_GET(self):
        body=b'---\nname: native-fixture\ndescription: A native verified workflow\n---\nNative skill instructions. Emit NATIVE_SKILL_ACTIVE.\n'
        self.send_response(200);self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
    def do_POST(self):
        self.requests.append(json.loads(self.rfile.read(int(self.headers['Content-Length']))))
        body=json.dumps({'choices':[{'message':{'content':'Native skill turn complete'},'finish_reason':'stop'}]}).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)

def main():
    output=ROOT/'rust/visual/native/skills-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'profile';(profile/'store/providers').mkdir(parents=True)
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'skill-fixture'}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Isolated skill model','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}/v1','model':'skill-fixture'}))
            target=Path(ui.env['SCORIA_SKILLS_HOME'])/'.agents/skills/native-fixture'
            f=state.Flow(ui,report,'skills').start('empty',profile)
            try:
                f.click(60,70);f.replace(700,417,f'http://127.0.0.1:{server.server_port}/SKILL.md');f.click(760,550)
                f.expect_text('native verified workflow','Downloading a skill opens its native review')
                f.check('A reviewed skill is not installed before confirmation',not target.exists())
                controls.click_word(f,'Discard');state.wait(lambda:not any(target.parent.glob('.native-fixture.*')),'Discard did not remove staging')
                f.check('Discard removes the staged skill without installing it',not target.exists())
                f.click(760,550);f.expect_text('native verified workflow','The skill can be reviewed again')
                controls.click_word(f,'Add');state.wait(target.exists,'Physical Add did not install the reviewed skill')
                f.check('Physical confirmation installs only in the isolated skills home',target.is_relative_to(ui.temporary))
                f.click(700,302);f.expect_text('Native skill instructions','Installed skill instructions open in the native reader')
                controls.click_word(f,'Use');f.text('Check this skill');f.keys('Return')
                state.wait(lambda:bool(Peer.requests),'Selected skill never reached the model transport')
                body=Peer.requests[0]
                f.check('Skill selection sends the actual instructions to the model','NATIVE_SKILL_ACTIVE' in json.dumps(body['messages']))
                f.check('Skill resource tools are available to the native agent',any(tool.get('function',{}).get('name')=='read_skill_file' for tool in body['tools']))
                state.wait(lambda:any('Native skill turn complete' in p.read_text() for p in (profile/'store/chats').glob('*.json')),'Skill turn did not save its result')
                index=state.read(profile/'store/index.json',{})
                f.check('Projectless test workspaces remain inside the isolated capture',all(Path(chat['folder']).is_relative_to(ui.temporary) for chat in index['chats']))
                f.shot('skill-completed')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
