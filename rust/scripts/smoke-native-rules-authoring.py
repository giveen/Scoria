#!/usr/bin/env python3
"""Real Rules authoring controls with an owned loopback peer and disposable profiles."""
import importlib.util,json,os,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image
ROOT=Path(__file__).resolve().parents[2]
def module(name,file):
    spec=importlib.util.spec_from_file_location(name,Path(__file__).with_name(file));result=importlib.util.module_from_spec(spec);spec.loader.exec_module(result);return result
r=module('rules_author_controls','smoke-native-rules-editor.py');clipboard=module('rules_private_clipboard','rules-ui-clipboard.py')
class Peer(BaseHTTPRequestHandler):
    mode='compose';rows=[];release=threading.Event();revision=0
    def log_message(self,*_):pass
    def do_GET(self):
        body=json.dumps({'data':[{'id':'owned-rules','name':'Owned rules model','context_window':128000}]}).encode();self.send_response(200);self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
    def do_POST(self):
        request=json.loads(self.rfile.read(int(self.headers['Content-Length'])));mode=Peer.mode;Peer.rows.append({'mode':mode,'path':self.path,'body':request})
        if mode=='hold':Peer.release.wait(15)
        if mode=='invalid':content='Owned invalid response: this is not JSON.'
        else:
            name={'compose':'OWNED_COMPOSED_RULE','revise':'OWNED_REVISED_RULE','adapt':'OWNED_ADAPTED_RULE','hold':'OWNED_CANCELLED_RULE'}[mode]
            if mode=='revise':Peer.revision+=1;name+='_'+str(Peer.revision)
            kind={'compose':'ask','revise':'context','adapt':'log','hold':'ask'}[mode]
            action={'type':kind}
            if kind=='context':action['text']='Owned revised context'
            content=json.dumps({'id':'model-attempted-id-'+mode,'name':name,'event':'PreToolUse','matcher':'Bash|PowerShell','if':[],'then':[action]})
        data=('data: '+json.dumps({'choices':[{'delta':{'content':content},'finish_reason':None}]})+'\n\ndata: '+json.dumps({'choices':[{'delta':{},'finish_reason':'stop'}],'usage':{'prompt_tokens':5,'completion_tokens':20}})+'\n\ndata: [DONE]\n\n').encode()
        try:self.send_response(200);self.send_header('Content-Type','text/event-stream');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
        except(BrokenPipeError,ConnectionResetError):pass
def profile(ui,name,rules,port):
    path=r.profile(ui,name,rules);file=path/'store/providers/custom.json';config=json.loads(file.read_text());config['base_url']=f'http://127.0.0.1:{port}';file.write_text(json.dumps(config));return path
def wait_name(f,name):
    def current():
        f.click(726,174);f.keys('ctrl+a','ctrl+c');return clipboard.read(f.ui)==name
    r.wait(current,'Actual native name input did not become '+name,timeout=20)
    f.keys('Right')
def primary(f,lowest=True):
    end=time.monotonic()+12
    while time.monotonic()<end:
        file=f.ui.output/f.ui.shot(f.window,'author-primary-observation')
        with Image.open(file)as raw:
            image=raw.convert('RGB');rows=[]
            for y in range(200,min(732,image.height)):
                points=[x for x in range(454,min(998,image.width))if image.getpixel((x,y))==(255,122,61)]
                if len(points)>45:rows.append((y,points))
        if rows:
            y,points=rows[-8 if lowest and len(rows)>8 else 8 if len(rows)>8 else 0];f.click((points[0]+points[-1])//2,y);return
        time.sleep(.1)
    raise AssertionError('Enabled Source primary Rules control did not appear')
def main():
    output=Path(os.environ.get('SCORIA_RULES_AUTHORING_OUTPUT',ROOT/'rust/visual/native/rules-authoring-smoke'));output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'matched_screens':{},'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start();fixture=json.loads(r.FIXTURE.read_text())
    try:
        with r.cap.NativeCapture(Path(os.environ.get('SCORIA_RULES_AUTHORING_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;Peer.rows=[]
            f=r.Flow(ui,report,profile(ui,'compose',[],server.server_port))
            try:
                Peer.mode='compose';f.click(650,258);f.text('Ask me before owned commands');f.keys('Return');wait_name(f,'OWNED_COMPOSED_RULE');f.shot('composed-draft')
                f.check('Composing real words creates a draft without saving it',f.rules()==[])
                Peer.mode='revise';f.click(650,230);f.text('Tell the agent the owned revised context before the first save');f.keys('Return');wait_name(f,'OWNED_REVISED_RULE_1');f.shot('revised-before-first-save')
                f.check('Revising a composed draft remains unsaved until explicit Turn on',f.rules()==[])
                primary(f);r.wait(lambda:len(f.rules())==1,'Turn on did not save composed rule');saved_id=f.rules()[0]['id']
                f.check('Turn on saves the revised draft and its real identity',bool(saved_id)and f.rules()[0]['on']is True and f.rules()[0]['name']=='OWNED_REVISED_RULE_1')
                f.check('Temporary words presentation does not invent saved metadata','words'not in f.rules()[0])
                Peer.mode='revise';f.click(520,420);f.click(650,230);f.keys('ctrl+a');f.text('Tell the agent the owned revised context again');f.keys('Return');wait_name(f,'OWNED_REVISED_RULE_2');f.shot('revised');f.click(982,174)
                r.wait(lambda:f.rules()[0]['name']=='OWNED_REVISED_RULE_2','Done did not save revision')
                f.check('A model revision cannot replace the existing app-owned rule identity',f.rules()[0]['id']==saved_id and f.rules()[0]['then']==[{'type':'context','text':'Owned revised context'}])
            finally:f.close()
            f=r.Flow(ui,report,profile(ui,'adapt',[],server.server_port))
            try:
                Peer.mode='adapt';f.click(650,258);f.text(json.dumps(fixture['rules'][-1]));f.keys('Return');time.sleep(.4);primary(f,lowest=False);wait_name(f,'OWNED_ADAPTED_RULE');f.shot('adapted-draft');primary(f)
                r.wait(lambda:len(f.rules())==1,'Adapted draft did not save');report['adapted_saved']=f.rules()
                f.check('Adaptation saves supported actions with a fresh pasted identity',f.rules()[0]['id'].startswith('r')and f.rules()[0]['id']not in[fixture['rules'][-1]['id'],'model-attempted-id-adapt']and f.rules()[0]['then']==[{'type':'log'}])
                f.check('Adaptation retains source import metadata',f.rules()[0].get('from',{}).get('kind')=='claude-code'and f.rules()[0].get('from',{}).get('adapted')is True)
            finally:f.close()
            path=profile(ui,'cancel',[],server.server_port);f=r.Flow(ui,report,path)
            try:
                Peer.mode='hold';Peer.release.clear();before=len(Peer.rows);f.click(650,258);f.text('Hold this owned rule composition');f.keys('Return');r.wait(lambda:len(Peer.rows)>before,'Held authoring request did not start');f.shot('held-before-quit');f.keys('ctrl+q');r.wait(lambda:f.process.poll()is not None,'Quit hung on owned rule authoring',timeout=8);Peer.release.set();time.sleep(.2)
                f.check('Quit cancels held authoring without persisting an unreviewed rule',f.rules()==[])
            finally:Peer.release.set();f.close()
            f=r.Flow(ui,report,path)
            try:f.check('Cancelled authoring stays absent after restart',f.rules()==[]);f.shot('cancel-restarted')
            finally:f.close()
            f=r.Flow(ui,report,profile(ui,'invalid',[],server.server_port))
            try:
                Peer.mode='invalid';before=len(Peer.rows);f.click(650,258);f.text('Make an owned invalid-response fixture');f.keys('Return');r.wait(lambda:len(Peer.rows)>=before+3,'Source three-attempt authoring repair did not finish');time.sleep(.5);f.shot('invalid-response')
                f.check('Invalid model replies use three bounded attempts without saving a rule',len(Peer.rows)==before+3 and f.rules()==[])
            finally:f.close()
            report['requests']=Peer.rows
            revisions=[row['body']['messages'][-1]['content']for row in Peer.rows if row['mode']=='revise']
            f.check('Real revise requests contain the exact edited words',len(revisions)==2 and 'What the user wants changed: Tell the agent the owned revised context before the first save\n' in revisions[0] and 'What the user wants changed: Tell the agent the owned revised context again\n' in revisions[1])
            f.check('Every Rules model request is an effect-free 1200-token side request',all(not row['body'].get('tools')and row['body'].get('max_tokens')==1200 for row in Peer.rows))
    except BaseException as error:report['error']=repr(error);report['requests']=Peer.rows;raise
    finally:Peer.release.set();server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
