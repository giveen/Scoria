#!/usr/bin/env python3
"""Physical Economy settings, non-destructive compaction and resumed model history."""
import importlib.util
import json
from pathlib import Path
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls)
state=controls.state

class Peer(BaseHTTPRequestHandler):
    requests=[]
    empty=False
    def log_message(self,*_):pass
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));self.requests.append(body)
        summary=any('You compress a long conversation' in m.get('content','') for m in body['messages'] if isinstance(m.get('content'),str))
        text=('' if self.empty else 'SUMMARY_FIXTURE: The user requested a native summary; preserve exact task state.') if summary else 'Completed native task'
        reply=json.dumps({'choices':[{'message':{'content':text},'finish_reason':'stop'}],'usage':{'total_tokens':5}}).encode()
        self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(reply)));self.end_headers();self.wfile.write(reply)

def main():
    output=ROOT/'rust/visual/native/economy-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            profile=ui.temporary/'economy-profile';(profile/'store/providers').mkdir(parents=True)
            (profile/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'economy-fixture','mode':'ask'}))
            (profile/'store/providers/custom.json').write_text(json.dumps({'id':'custom','name':'Economy mock','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'economy-fixture'}))
            f=state.Flow(ui,report,'economy').start('empty',profile)
            try:
                f.click(650,500);f.text('Preserve original conversation');f.keys('Return')
                state.wait(lambda:len(Peer.requests)==1,'Initial model turn not sent')
                state.wait(lambda:any('Completed native task' in p.read_text() for p in (profile/'store/chats').glob('*.json')),'Initial model turn not saved')
                chat=next((profile/'store/chats').glob('*.json'));before=state.read(chat)['messages']
                f.click(1078,698);f.shot('opened')
                controls.click_word(f,'100K')
                state.wait(lambda:state.read(profile/'store/economy.json',{}).get('value')==100000,'Economy value not saved')
                index=state.read(profile/'store/index.json')
                f.check('Economy selection persists in global defaults and chat metadata',index['chats'][0]['economy']==100000 and state.read(profile/'store/economy.json')['version']==2)
                controls.click_word(f,'Compact')
                state.wait(lambda:any(m.get('role')=='compact' for m in state.read(chat)['messages']),'Manual summary not saved')
                saved=state.read(chat)['messages']
                f.check('Successful compaction retains the complete original transcript',saved[:len(before)]==before and saved[-1]['summary'].startswith('SUMMARY_FIXTURE:'))
                f.check('Summary request is bounded and has no executable tools',Peer.requests[1].get('max_tokens')==8000 and not Peer.requests[1].get('tools'))
                f.shot('summary-saved')
                f.click(650,752);f.text('Continue after summary');f.keys('Return')
                state.wait(lambda:len(Peer.requests)==3,'Turn after summary did not reach provider')
                state.wait(lambda:len(state.read(chat)['messages'])>=5,'Resumed turn did not persist')
                f.check('Next model request uses the summary context',any('SUMMARY_FIXTURE:' in m.get('content','') for m in Peer.requests[2]['messages'] if isinstance(m.get('content'),str)))
                f.check('Agent checkpoint preserves old messages and summary marker',state.read(chat)['messages'][:len(saved)]==saved)
                before_failure=state.read(chat)
                Peer.empty=True
                f.click(1078,698);controls.click_word(f,'Compact')
                f.expect_text('empty summary','Empty summary is reported in the native app')
                f.check('Failed compaction leaves the complete saved conversation unchanged',state.read(chat)==before_failure)
                f.shot('failed-summary-preserved')
            finally:f.close()
            Peer.empty=False
            auto=ui.temporary/'automatic-profile';(auto/'store/providers').mkdir(parents=True);(auto/'store/chats').mkdir()
            (auto/'store/native-preferences.json').write_text(json.dumps({'provider':'custom','model':'economy-fixture','mode':'ask'}))
            (auto/'store/providers/custom.json').write_text((profile/'store/providers/custom.json').read_text())
            (auto/'store/native-models.json').write_text(json.dumps([{'id':'economy-fixture','api':'economy-fixture','provider':'custom','context':12000,'output':1800}]))
            (auto/'store/index.json').write_text(json.dumps({'version':1,'chats':[{'id':'automatic-economy','title':'Automatic context test','folder':str(ui.temporary/'workspace'),'model':'economy-fixture','nativeProvider':'custom'}]}))
            long_text='LONG_TRANSCRIPT_VALUE ' * 2200
            originals=[{'role':'user','text':'Large saved request','content':long_text},{'role':'assistant','content':'Previous complete answer','text':'Previous complete answer'}]
            auto_chat=auto/'store/chats/automatic-economy.json';auto_chat.write_text(json.dumps({'version':1,'messages':originals,'tokens':20000}))
            start=len(Peer.requests)
            f=state.Flow(ui,report,'automatic-economy').start('empty',auto)
            try:
                f.click(100,260);f.click(650,752);f.text('Continue large task');f.keys('Return')
                state.wait(lambda:any(m.get('role')=='compact' for m in state.read(auto_chat)['messages']),'Automatic compaction never saved a marker',timeout=30)
                state.wait(lambda:any(m.get('text')=='Completed native task' for m in state.read(auto_chat)['messages'][3:]),'Automatic compaction did not resume the user turn',timeout=30)
                summaries=[body for body in Peer.requests[start:] if any('You compress a long conversation' in m.get('content','') for m in body['messages'] if isinstance(m.get('content'),str))]
                f.check('Oversized context is summarized in multiple complete requests before sending',len(summaries)>1)
                f.check('Automatic compaction keeps every original saved message',state.read(auto_chat)['messages'][:2]==originals)
                last=Peer.requests[-1]['messages']
                f.check('Automatic compaction resumes the pending user message with summary context',last[-1]['content']=='Continue large task' and any('SUMMARY_FIXTURE:' in m.get('content','') for m in last if isinstance(m.get('content'),str)))
                f.shot('automatic-completed')
            finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
