#!/usr/bin/env python3
"""Owned native plan island persistence, full proofs and protected view guards."""
import importlib.util,json,os,time,subprocess,threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('plan_controls',Path(__file__).with_name('smoke-native-controls.py'));controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
FIXTURE=json.loads((ROOT/'rust/visual/fixtures/live-plan.json').read_text())
class Peer(BaseHTTPRequestHandler):
 requests=[];step=0
 def log_message(self,*_):pass
 def do_GET(self):
  self.send_response(200);self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(b'{"data":[]}')
 def do_POST(self):
  body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
  if body.get('max_tokens')==400 and not body.get('tools'):message={'content':'{"unmet":[]}'};finish='stop'
  else:
   sequence=[('plan',{'action':'start','steps':['Write owned report','Check saved report']}),('write_file',{'path':'owned-report.md','content':'# Owned report\n\nThe fixture report was written and checked.','description':'Write the owned fixture report'}),('read_file',{'path':'owned-report.md'}),('plan',{'action':'done','step':1,'proof':'Read owned-report.md back and saw the expected heading and fixture report text.'}),('read_file',{'path':'owned-report.md'}),('plan',{'action':'done','step':2,'proof':'Read the saved report again and checked the complete owned request against its actual contents.'})]
   index=self.step;type(self).step+=1
   if index<len(sequence):
    name,args=sequence[index];message={'role':'assistant','content':'Working on the owned plan.','tool_calls':[{'id':'owned-plan-'+str(index),'type':'function','function':{'name':name,'arguments':json.dumps(args)}}]};finish='tool_calls'
   else:message={'role':'assistant','content':'PLAN_COMPLETED'};finish='stop'
  data=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':2}}).encode()
  try:self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
  except(BrokenPipeError,ConnectionResetError):pass
def live_profile(ui,port):
 path=ui.temporary/'live-plans';store=path/'store';(store/'chats').mkdir(parents=True);(store/'providers').mkdir();workspace=ui.temporary/'live-workspace';workspace.mkdir()
 for key in ['quick','awake','notify']:(path/(key+'.json')).write_text('{"on":false}')
 (store/'native-preferences.json').write_text(json.dumps({'mode':'full','workspace':str(workspace),'provider':'custom','model':'custom:plan-fixture'}))
 (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned plan provider','kind':'openai','base_url':f'http://127.0.0.1:{port}/v1','model':'plan-fixture'}))
 (store/'native-models.json').write_text(json.dumps([{'id':'custom:plan-fixture','api':'plan-fixture','provider':'custom','name':'Owned plan model','tools':True,'context':128000}]))
 (store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':'proof','title':'Live plan','folder':str(workspace),'model':'custom:plan-fixture','nativeProvider':'custom','created':1,'updated':1}],'folders':[],'home':{'collapsed':False}}))
 chat=store/'chats/proof.json';chat.write_text('{"version":1,"messages":[],"tokens":0}');return path,chat,workspace
def profile(ui):
 path=ui.temporary/'plans';store=path/'store';(store/'chats').mkdir(parents=True);workspace=ui.temporary/'workspace';workspace.mkdir()
 for key in ['quick','awake','notify']:(path/(key+'.json')).write_text('{"on":false}')
 (store/'native-preferences.json').write_text(json.dumps({'mode':'ask','workspace':str(workspace)}))
 (store/'index.json').write_text(json.dumps({'version':1,'chats':[{'id':'proof','title':'Owned plan','folder':str(workspace),'created':1,'updated':1}],'folders':[],'home':{'collapsed':False}}))
 chat=store/'chats/proof.json';save(chat,FIXTURE['plan']);return path,chat
def save(chat,plan,later=False):
 messages=[{'role':'user','text':FIXTURE['prompt'],'content':FIXTURE['prompt']},{'role':'assistant','text':FIXTURE['reply'],'content':FIXTURE['reply'],'plan':plan}]
 if later:messages.append({'role':'user','text':'Next owned task','content':'Next owned task'})
 chat.write_text(json.dumps({'version':1,'messages':messages,'tokens':12}))
def expect_flat(f,text,label):
 state.wait(lambda:text.replace(' ','').casefold()in f.ocr().replace(' ','').casefold(),label);f.check(label,True)
def expect_panel(f,text,label):
 def read():
  from PIL import Image,ImageOps,ImageEnhance
  screenshot=f.ui.output/f.shot('panel-read');target=f.ui.temporary/'plan-panel-ocr.png'
  with Image.open(screenshot)as image:
   crop=image.crop((525,0,987,420)).resize((924,840));ImageEnhance.Contrast(ImageOps.autocontrast(crop.convert('L'))).enhance(1.6).save(target)
  return subprocess.run(['tesseract',str(target),'stdout','--psm','6'],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True,check=True).stdout
 state.wait(lambda:text.casefold()in read().casefold(),label);f.check(label,True)
def main():
 output=Path(os.environ.get('SCORIA_PLAN_OUTPUT',ROOT/'rust/visual/native/plan-smoke'));output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
 server=ThreadingHTTPServer(('127.0.0.1',0),Peer);thread=threading.Thread(target=server.serve_forever);thread.start()
 try:
  with state.capture.NativeCapture(Path(os.environ.get('SCORIA_PLAN_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
   report['binary_sha256']=ui.binary_sha256;path,chat=profile(ui);f=state.Flow(ui,report,'plan').start('empty',path)
   try:
    controls.open_saved_chat(f,'proof');f.expect_text('Check the result','Imported open plan appears in the header');f.shot('active');controls.click_word(f,'Check',min_x=350);expect_flat(f,'1 of 2 steps','Panel counts done steps without dropped steps');expect_panel(f,'owned-note.txt read back','Actual verification label is visible');f.shot('panel');f.keys('Tab','space');expect_panel(f,'without losing','Keyboard opens the full proof without dropping text');f.shot('proof');f.keys('Escape');f.expect_text('Check the result','Escape closes the island and restores its capsule');f.keys('Return');expect_flat(f,'1 of 2 steps','Enter reopens the focused capsule');f.click(1100,480);f.expect_text('Check the result','Outside click closes the island');f.check('Plan UI does not change the persisted source plan',state.read(chat)['messages'][1]['plan']==FIXTURE['plan'])
    f.close();waiting={**FIXTURE['plan'],'wait':'Please choose the next owned check.'};save(chat,waiting);f.start('empty',path);controls.open_saved_chat(f,'proof');f.expect_text('Waiting for you','Saved wait state has the waiting capsule');f.shot('waiting');controls.click_word(f,'Waiting',min_x=350);f.expect_text('Please choose the next owned check.','Waiting panel shows the actual reason');f.shot('waiting-panel');f.keys('Escape');f.close()
    finished={**FIXTURE['plan'],'steps':[{**step,'state':'done','proof':'Read the result and checked the expected value.','by':'check','saw':[{'k':'check','command':'owned check'}]}if step['state']=='open'else step for step in FIXTURE['plan']['steps']]};save(chat,finished);f.start('empty',path);controls.open_saved_chat(f,'proof');f.expect_text('Done','Completed saved plan retains its finished capsule');f.shot('finished');controls.click_word(f,'Done',min_x=350);expect_flat(f,'2 of 2 steps','Finished panel shows checked proof and final count');f.shot('finished-panel');f.close();save(chat,finished,later=True);f.start('empty',path);controls.open_saved_chat(f,'proof');f.expect_text('Next owned task','New user message remains saved after the completed plan');f.check('Completed capsule hides after a later real user message','Done'not in f.ocr());f.shot('after-user')
   finally:f.close()
   path,chat,workspace=live_profile(ui,server.server_port);f=state.Flow(ui,report,'live-plan').start('empty',path)
   try:
    controls.open_saved_chat(f,'proof');controls.click_word(f,'anything',min_x=300);f.text('Create and read back an owned report, then check it. Keep every effect inside this fixture.');f.keys('Return');f.expect_text('PLAN_COMPLETED','Actual plan tool calls complete after native readback and document proof');saved=state.read(chat);plans=[m['plan']for m in saved['messages']if m.get('plan')];f.check('Actual closed steps persist on their owning assistant replies',len(plans)>=3 and all(s['state']=='done'for s in plans[-1]['steps']));f.check('Proof records actual checked-by evidence rather than silently closing',all(s.get('by')and isinstance(s.get('saw'),list)for s in plans[-1]['steps']));f.check('Actual native file write/read stays inside owned fixture',(workspace/'owned-report.md').read_text()=='# Owned report\n\nThe fixture report was written and checked.');judge=[r for r in Peer.requests if r.get('max_tokens')==400 and not r.get('tools')];f.check('Separate actual document judge uses the turn model with no tools and Source answer budget',len(judge)>=1 and all(r['model']=='plan-fixture'and 'The files as they are now:'in r['messages'][-1]['content']for r in judge));f.shot('completed');controls.click_word(f,'Done',min_x=350);expect_flat(f,'2 of 2 steps','Actual completed plan island shows both verified steps');f.shot('completed-panel');report['live_plan_requests']=Peer.requests
   finally:f.close()
 except BaseException as error:report['error']=repr(error);raise
 finally:server.shutdown();server.server_close();thread.join();report['live_plan_requests']=Peer.requests;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
