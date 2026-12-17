#!/usr/bin/env python3
"""Owned loopback turns prove scaled split inputs and live zoom retain busy owners."""
import importlib.util,json,os,re,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('size_smoke',Path(__file__).with_name('smoke-native-size.py'));size=importlib.util.module_from_spec(spec);spec.loader.exec_module(size);state=size.state
def main():
    output=ROOT/'rust/visual/native/size-split-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};requests=[];release=threading.Event()
    class Peer(BaseHTTPRequestHandler):
        def log_message(self,*args):pass
        def do_GET(self):
            report.setdefault('catalogue_gets',[]).append(self.path)
            body=json.dumps({'data':[{'id':'size-split','context_length':131072}]}).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
        def do_POST(self):
            body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));requests.append(body);text=body['messages'][-1]['content']
            if text=='Primary pending':release.wait(30)
            body=json.dumps({'choices':[{'message':{'content':'Finished: '+text},'finish_reason':'stop'}]}).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
    peer=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=peer.serve_forever,daemon=True).start();size.Capture.display_size='3840x2160x24'
    try:
        with size.Capture(Path(os.environ.get('SCORIA_SIZE_BINARY','/tmp/scoria-size-pin/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            for zoom,next_zoom in [(.8,.9),(1.,1.1),(1.25,1.5),(2.,2.5)]:
                requests.clear();release.clear();profile=ui.temporary/('split-'+str(zoom));store=profile/'store';(store/'providers').mkdir(parents=True)
                for name in ['awake','notify','quick']:(profile/(name+'.json')).write_text('{"on":false}')
                (profile/'size.json').write_text(json.dumps({'choice':zoom}))
                (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'custom:size-split','mode':'ask'}))
                (store/'native-models.json').write_text(json.dumps([{'id':'custom:size-split','api':'size-split','provider':'custom','name':'Owned split peer','context':131072,'tools':True,'vision':True}]))
                (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned split peer','base_url':f'http://127.0.0.1:{peer.server_port}','model':'size-split','kind':'openai'}))
                flow=state.Flow(ui,report,'size-split-'+str(zoom)).start('empty',profile)
                def saved():return '\n'.join(path.read_text() for path in (store/'chats').glob('*.json'))
                try:
                    flow.keys('ctrl+n');flow.text('Primary pending');flow.keys('Return')
                    flow.shot('request-wait')
                    state.wait(lambda:len(requests)==1,'Primary scaled input never reached owned peer')
                    width=ui.geometry(flow.window)['WIDTH'];flow.click(round(width-130*zoom),round(32*zoom));time.sleep(.4)
                    flow.shot('split-opened')
                    flow.text('Secondary independent');flow.keys('Return')
                    state.wait(lambda:len(requests)==2,'Scaled split second input never reached owned peer')
                    state.wait(lambda:'Finished: Secondary independent' in saved(),'Secondary reply did not persist')
                    flow.check('Scaled split sends independent second history at'+str(zoom),'Primary pending' not in json.dumps(requests[1]))
                    flow.shot('busy-independent')
                    flow.keys('ctrl+equal');state.wait(lambda:state.read(profile/'size.json',{}).get('choice')==next_zoom,'Busy zoom shortcut did not apply')
                    release.set();state.wait(lambda:'Finished: Primary pending' in saved(),'Live zoom lost primary busy turn')
                    flow.check('Live zoom retains both turn owners without resending at'+str(zoom),len(requests)==2 and 'Finished: Secondary independent' in saved())
                    hints=state.capture.run(['xprop','-id',flow.window,'WM_NORMAL_HINTS'],ui.env).stdout
                    minimum=re.search(r'minimum size:\s*(\d+) by (\d+)',hints)
                    wanted=(round(1000*next_zoom),round(540*next_zoom))
                    flow.check('Split installs source doubled minimum at'+str(next_zoom),minimum is not None and tuple(map(int,minimum.groups()))==wanted,{'wanted':wanted,'hints':hints})
                    flow.shot('zoomed-complete')
                finally:release.set();flow.close()
    except Exception as error:report['error']=str(error);raise
    finally:release.set();peer.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
