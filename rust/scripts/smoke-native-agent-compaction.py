#!/usr/bin/env python3
"""Physical tool turn -> automatic in-loop summaries -> saved original transcript, including failure."""
import importlib.util
import json
from pathlib import Path
import threading
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('loop_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state


class Peer(BaseHTTPRequestHandler):
    requests=[]
    empty=False
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
        text='\n'.join(message.get('content','') for message in body['messages'] if isinstance(message.get('content'),str))
        if 'You compress a long conversation' in text:
            message={'content':'' if self.empty else 'LOOP_SUMMARY: Read large.txt; preserve the completed read and continue the task.'};finish='stop'
        elif 'LOOP_SUMMARY:' in text or any(message['role']=='tool' for message in body['messages']):
            message={'content':'Completed resumed loop'};finish='stop'
        else:
            message={'content':'Reading the requested file','tool_calls':[{'id':'loop-read','type':'function','function':{'name':'read_file','arguments':json.dumps({'path':'large.txt'})}}]};finish='tool_calls'
        reply=json.dumps({'choices':[{'message':message,'finish_reason':finish}],'usage':{'total_tokens':5}}).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)


def main():
    output=ROOT/'rust/visual/native/agent-compaction-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};peer=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=peer.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            for failure in [False,True]:
                Peer.empty=failure;start=len(Peer.requests)
                profile=ui.temporary/('failure-profile' if failure else 'success-profile');store=profile/'store';(store/'providers').mkdir(parents=True)
                workspace=ui.temporary/('failure-workspace' if failure else 'success-workspace');workspace.mkdir()
                original='ordinary material about the current task '*1400;(workspace/'large.txt').write_text(original)
                (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'loop-fixture','mode':'ask','workspace':str(workspace),'transparency':False}))
                (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Loop mock','kind':'openai','base_url':f'http://127.0.0.1:{peer.server_port}','model':'loop-fixture'}))
                (store/'native-models.json').write_text(json.dumps([{'id':'loop-fixture','api':'loop-fixture','provider':'custom','context':8000,'output':1800,'tools':True}]))
                f=state.Flow(ui,report,'loop-failure' if failure else 'loop-success').start('empty',profile)
                try:
                    f.click(650,500);f.text('Read the file and finish the task');f.keys('Return')
                    state.wait(lambda:bool(list((store/'chats').glob('*.json'))),'Tool chat was not created')
                    chat=next((store/'chats').glob('*.json'))
                    if failure:
                        f.expect_text('empty summary','In-loop summary failure is visible')
                        saved=state.read(chat)['messages']
                        f.check('Failed in-loop summary preserves its completed assistant/tool checkpoint',saved[0]['content']=='Read the file and finish the task' and any(message.get('role')=='tool' and 'ordinary material about the current task' in message['content'] for message in saved) and not any(message.get('role')=='compact' for message in saved))
                        f.check('Failed in-loop summary stops before another model or tool turn',len(Peer.requests[start:])==2)
                        f.shot('failed-summary-kept-tool-result')
                    else:
                        state.wait(lambda:any(message.get('text')=='Completed resumed loop' for message in state.read(chat)['messages']),'Compacted tool turn did not resume',timeout=30)
                        requests=Peer.requests[start:];saved=state.read(chat)
                        summaries=[body for body in requests if any('You compress a long conversation' in message.get('content','') for message in body['messages'] if isinstance(message.get('content'),str))]
                        f.check('Growing tool results trigger bounded multipart summaries during the same turn',len(summaries)>1 and requests[0].get('tools') and all(not body.get('tools') and body.get('max_tokens',0)<=1800 for body in summaries))
                        f.check('Persisted GUI chat retains the user, full tool result and compact marker',saved['messages'][0]['content']=='Read the file and finish the task' and any(message.get('role')=='tool' and 'ordinary material about the current task' in message['content'] for message in saved['messages']) and any(message.get('role')=='compact' and message.get('resume') for message in saved['messages']))
                        last=json.dumps(requests[-1]['messages'])
                        f.check('Resumed model request uses the summary instead of replaying the large result','LOOP_SUMMARY:' in last and 'Go on with the task' in last and 'ordinary material about the current task' not in last)
                        f.check('Token accounting includes both tool-loop calls and summary calls',saved['tokens']==5*len(requests))
                        f.shot('completed-after-in-loop-summary')
                    f.check('Compaction never edits the original workspace file',(workspace/'large.txt').read_text()==original)
                finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:peer.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')


if __name__=='__main__':main()
