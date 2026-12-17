#!/usr/bin/env python3
"""Actual conversation-owned HTTP server -> native preview proof, in private Xvfb."""
import importlib.util,json,os,subprocess,threading,time,ctypes
from pathlib import Path
from http.server import ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('plan_smoke',Path(__file__).with_name('smoke-native-plan.py'));plan=importlib.util.module_from_spec(spec);spec.loader.exec_module(plan)
controls=plan.controls;state=plan.state
class Peer(plan.Peer):
 workspace=None;requests=[];step=0
 def do_POST(self):
  body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
  if body.get('max_tokens')==400 and not body.get('tools'):message={'content':'{"unmet":[]}'};finish='stop'
  else:
   index=type(self).step;type(self).step+=1
   if index==0:name,args='plan',{'action':'start','steps':['Build the owned web preview','Verify the complete owned preview against the request']}
   elif index==1:name,args='write_file',{'path':'index.html','content':(self.workspace/'index.html').read_text(),'description':'Write the owned fixture web preview'}
   elif index==2:name,args='run_bash',{'command':"python3 http.server-owned.py >server-output.log 2>&1 & printf 'owned preview launched'",'description':'Start the owned fixture preview'}
   elif index in(3,4,6):
    port=json.loads((self.workspace/'ready.json').read_text())['port'];name,args='plan',{'action':'done','step':1 if index in(3,4)else 2,'proof':f'Opened http://127.0.0.1:{port}/ and verified the complete owned preview in desktop and phone, light and dark layouts. The actual page says OWNED_SERVER_PREVIEW.'}
   elif index==5:name,args='read_file',{'path':'index.html'}
   else:name=None;message={'content':'Owned server plan completed.'};finish='stop'
   if name:message={'role':'assistant','content':'Working on the owned web preview.','tool_calls':[{'id':'owned-server-'+str(index),'type':'function','function':{'name':name,'arguments':json.dumps(args)}}]};finish='tool_calls'
  data=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':2}}).encode()
  try:self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(data)));self.end_headers();self.wfile.write(data)
  except(BrokenPipeError,ConnectionResetError):pass
def main():
 output=Path(os.environ.get('SCORIA_SERVER_OUTPUT',ROOT/'rust/visual/native/command-server-smoke'));output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None}
 libc=ctypes.CDLL(None);assert libc.prctl(36,1,0,0,0)==0 # Owned child subreaper only for deterministic fixture cleanup.
 peer=ThreadingHTTPServer(('127.0.0.1',0),Peer);thread=threading.Thread(target=peer.serve_forever);thread.start();workspace=None;pid=None
 try:
  with state.capture.NativeCapture(Path(os.environ.get('SCORIA_SERVER_BINARY',ROOT/'rust/app/target/debug/scoria')),output,software=True)as ui:
   report['binary_sha256']=ui.binary_sha256;path,chat,workspace=plan.live_profile(ui,peer.server_port);Peer.workspace=workspace
   models=state.read(path/'store/native-models.json');models[0]['vision']=True;(path/'store/native-models.json').write_text(json.dumps(models))
   (workspace/'index.html').write_text('<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><title>Owned server preview</title></head><body style="margin:0;background:#eaf3ef;color:#183d2d;font:24px sans-serif"><main style="padding:32px"><h1>OWNED_SERVER_PREVIEW</h1><p>One private fixture, verified through the actual conversation server registry.</p></main></body></html>')
   (workspace/'http.server-owned.py').write_text("import http.server,json,os\nfrom pathlib import Path\nserver=http.server.ThreadingHTTPServer(('127.0.0.1',0),http.server.SimpleHTTPRequestHandler)\nserver.timeout=.1\nPath('ready.json').write_text(json.dumps({'pid':os.getpid(),'port':server.server_port}))\nwhile not Path('stop').exists():server.handle_request()\nserver.server_close()\n")
   f=state.Flow(ui,report,'command-server').start('empty',path)
   try:
    controls.open_saved_chat(f,'proof');controls.click_word(f,'anything',min_x=300);f.text('Build and check the owned web preview. Verify the actual page on desktop and phone before completing the plan.');f.keys('Return');state.wait(lambda:any(m.get('content')=='Owned server plan completed.'for m in state.read(chat)['messages']),'Actual owned server command and proof finish through the native agent');f.click(1100,420);f.scroll('down',35);f.expect_text('Owned server plan completed.','Actual owned server command and proof finish through the native agent')
    saved=state.read(chat);ready=state.read(workspace/'ready.json');pid=ready['pid'];report['listener']=ready
    tool=next(m for m in saved['messages']if m.get('name')=='run_bash'and m.get('role')=='tool');wire=tool['content'];f.check('Actual owned port note reaches the saved tool reply',f"now listens on port {ready['port']}, which this command opened."in wire)
    plans=[m['plan']for m in saved['messages']if m.get('plan')];step=plans[-1]['steps'][0];f.check('Actual preview proof closes only after the real gate',all(step['state']=='done'and bool(step.get('by'))for step in plans[-1]['steps']));f.check('Proof records real rendered site and screenshots',any(s.get('k')=='site'and s.get('shots')for s in step.get('saw',[])));f.shot('completed');controls.click_word(f,'Done',min_x=350);plan.expect_panel(f,'2 of 2 steps','Finished server plan island retains its actual checked steps');f.shot('completed-panel')
    report['saved_plan']=plans[-1];report['command_reply']=wire
    seen=[message for request in Peer.requests for message in request.get('messages',[])];pictures=[[part for part in message['content']if part.get('type')=='image_url']for message in seen if isinstance(message.get('content'),list)];f.check('Actual proof returns all four owned desktop/phone light/dark pictures to the model',any(len(parts)==4 for parts in pictures));f.check('Source two-phase proof first refuses and closes only after its pictures are returned',any(isinstance(message.get('content'),str)and message['content'].startswith('Step 1 is not closed yet:')for message in seen)and plans[-1]['steps'][0]['state']=='done')
   finally:
    if workspace:(workspace/'stop').write_text('stop')
    try:f.close()
    finally:
     # Reap while the owned workspace and its stop sentinel still exist,
     # including an assertion/OCR failure before the success path reads ready.
     ready=state.read(workspace/'ready.json',{}) if workspace else {}
     pid=ready.get('pid')
     if pid:
      assert isinstance(pid,int) and pid>1
      deadline=time.monotonic()+4
      while True:
       try:got,_=os.waitpid(pid,os.WNOHANG)
       except ChildProcessError:
        if Path(f'/proc/{pid}').exists():raise RuntimeError('Recorded fixture PID is live but not an owned child')
        break
       if got==pid:break
       if time.monotonic()>=deadline:raise RuntimeError('Owned fixture server did not exit/reap')
       time.sleep(.01)
      report['fixture_server_reaped']=True

 except BaseException as error:report['error']=repr(error);raise
 finally:
  if workspace and workspace.exists():(workspace/'stop').write_text('stop')
  peer.shutdown();peer.server_close();thread.join();report['requests']=Peer.requests;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
