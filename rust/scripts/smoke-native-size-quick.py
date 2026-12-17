#!/usr/bin/env python3
"""Actual global shortcut, custom resize and shared zoom on an owned X11 display."""
import importlib.util,json,os,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('size_smoke',Path(__file__).with_name('smoke-native-size.py'));size=importlib.util.module_from_spec(spec);spec.loader.exec_module(size);state=size.state
def main():
    device=float(os.environ.get('GPUI_X11_SCALE_FACTOR','1'))
    output=ROOT/('rust/visual/native/size-quick-smoke-hidpi' if device!=1 else 'rust/visual/native/size-quick-smoke');output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};requests=[]
    class Peer(BaseHTTPRequestHandler):
        def log_message(self,*args):pass
        def do_POST(self):
            body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));requests.append(body)
            body=json.dumps({'choices':[{'message':{'content':'Sized quick reply completed'},'finish_reason':'stop'}]}).encode();self.send_response(200);self.send_header('Content-Type','application/json');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)
    peer=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=peer.serve_forever,daemon=True).start();size.Capture.display_size='3840x2160x24'
    try:
        with size.Capture(Path(os.environ.get('SCORIA_SIZE_BINARY','/tmp/scoria-size-pin/scoria')),output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            for zoom in ([.8,1.25] if device!=1 else [.8,1.25,2.]):
                effective=zoom*device
                profile=ui.temporary/('quick-'+str(zoom));store=profile/'store';(store/'providers').mkdir(parents=True)
                for name in ['awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
                (profile/'quick.json').write_text(json.dumps({'on':True,'shortcut':'Ctrl+Alt+Q','width':380,'height':540,'fx':.5,'fy':.46}))
                (profile/'size.json').write_text(json.dumps({'choice':zoom}))
                (store/'native-preferences.json').write_text(json.dumps({'provider':'custom','model':'custom:size-quick','mode':'ask'}))
                (store/'native-models.json').write_text(json.dumps([{'id':'custom:size-quick','api':'size-quick','provider':'custom','name':'Owned quick peer','context':131072,'tools':True}]))
                (store/'providers/custom.json').write_text(json.dumps({'id':'custom','name':'Owned quick peer','base_url':f'http://127.0.0.1:{peer.server_port}','model':'size-quick','kind':'openai'}))
                flow=state.Flow(ui,report,'size-quick-'+str(zoom)).start('empty',profile);main_window=flow.window
                def quick():
                    found=state.capture.run(['xdotool','search','--all','--onlyvisible','--pid',str(flow.process.pid),'--name','^Scoria Quick Chat$'],ui.env,check=False)
                    return found.stdout.strip().splitlines()[-1] if found.returncode==0 and found.stdout.strip() else None
                try:
                    flow.keys('ctrl+alt+q');state.wait(lambda:quick() is not None,'Private shortcut did not open Quick')
                    flow.window=quick();state.capture.run(['xdotool','windowmove',flow.window,'0','0'],ui.env)
                    bounds=ui.geometry(flow.window)
                    flow.check('Quick physical card uses shared size at'+str(zoom),(bounds['WIDTH'],bounds['HEIGHT'])==(round(380*effective),round(540*effective)),bounds)
                    flow.shot('opened')
                    count=len(requests);flow.text('Sized quick task');flow.keys('Return');state.wait(lambda:len(requests)>count,'Scaled Quick composer input did not reach owned peer')
                    state.wait(lambda:any('Sized quick reply completed' in p.read_text() for p in (store/'chats').glob('*.json')),'Scaled Quick reply did not persist')
                    flow.check('Scaled Quick retains real chat/composer ownership at'+str(zoom),requests[-1]['model']=='size-quick')
                    width,height=bounds['WIDTH'],bounds['HEIGHT'];x=round(width-12*effective);y=round(height-12*effective)
                    state.capture.run(['xdotool','mousemove','--window',flow.window,str(x),str(y),'mousedown','1'],ui.env);time.sleep(.15)
                    state.capture.run(['xdotool','mousemove','--window',flow.window,str(round(x+100*effective)),str(round(y+80*effective))],ui.env);time.sleep(.3)
                    state.capture.run(['xdotool','mouseup','1'],ui.env)
                    state.wait(lambda:state.read(profile/'quick.json',{}).get('width')==480,'Scaled Quick grip did not save logical width')
                    config=state.read(profile/'quick.json');bounds=ui.geometry(flow.window)
                    flow.check('Quick resize stores page units without double zoom at'+str(zoom),config['height']==620 and (bounds['WIDTH'],bounds['HEIGHT'])==(round(480*effective),round(620*effective)),{'config':config,'bounds':bounds,'device_scale':device,'app_zoom':zoom})
                    hints=state.capture.run(['xprop','-id',flow.window,'WM_NORMAL_HINTS'],ui.env).stdout
                    flow.check('Programmatic Quick resize updates native non-resizable hints at'+str(zoom),f"minimum size: {bounds['WIDTH']} by {bounds['HEIGHT']}" in hints and f"maximum size: {bounds['WIDTH']} by {bounds['HEIGHT']}" in hints,hints)
                    flow.shot('resized')
                    flow.keys('ctrl+alt+q');state.wait(lambda:quick() is None,'Shortcut did not hide scaled Quick')
                    flow.window=main_window;state.capture.run(['xdotool','windowfocus',main_window],ui.env);flow.keys('ctrl+0');state.wait(lambda:state.read(profile/'size.json',{}).get('choice')=='auto','Main Fit reset did not persist')
                    flow.keys('ctrl+alt+q');state.wait(lambda:quick() is not None,'Quick did not reopen after shared fit reset');flow.window=quick()
                    state.wait(lambda:ui.geometry(flow.window)['WIDTH']==960,'Quick did not refit to automatic screen size')
                    flow.check('Quick refits to global auto after main-window change at'+str(zoom),ui.geometry(flow.window)['HEIGHT']==1240)
                    flow.shot('auto-refitted')
                finally:flow.window=main_window;flow.close()
    except Exception as error:report['error']=str(error);raise
    finally:peer.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
