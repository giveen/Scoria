#!/usr/bin/env python3
"""Unavailable canonical models fall back and persist across real native turns."""
import importlib.util,json,threading
from pathlib import Path
from http.server import ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('fallback_picker',Path(__file__).with_name('smoke-native-model-picker.py'))
picker=importlib.util.module_from_spec(spec);spec.loader.exec_module(picker);state=picker.state
def main():
    output=ROOT/'rust/visual/native/model-fallback-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),picker.Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            for history in [False,True]:
                label='existing' if history else 'new';path=picker.profile(ui,'fallback-'+label,server.server_port,[picker.row('available','AvailableModel')],'local:removed',history)
                prefs=path/'store/native-preferences.json';preferences=state.read(prefs);preferences['provider']='local';preferences['workspace']=str(ui.temporary/'workspace');prefs.write_text(json.dumps(preferences));saved=prefs.read_bytes();index=path/'store/index.json'
                if history:
                    data=state.read(index);data['chats'][0]['nativeProvider']='local';data['folders']=[{'path':data['chats'][0]['folder'],'name':'Owned fallback project','collapsed':False}];index.write_text(json.dumps(data))
                f=state.Flow(ui,report,'model-fallback-'+label).start('empty',path)
                try:
                    if history:picker.controls.click_word(f,'Switching',min_x=20)
                    for turn in [1,2]:
                        before=len(picker.Peer.requests);f.click(650,745 if history or turn==2 else 500);f.text(f'FALLBACK_{label}_{turn}');f.keys('Return')
                        state.wait(lambda:len(picker.Peer.requests)>before,'Fallback did not reach owned peer')
                        state.wait(lambda:state.read(index,{}).get('chats',[{}])[0].get('model')=='custom:available','Effective fallback was not persisted')
                        chat=state.read(index)['chats'][0];body=path/'store/chats'/f'{chat["id"]}.json'
                        state.wait(lambda:sum(entry.get('role')=='assistant' and 'Preserve the original project folder' in entry.get('content','') for entry in state.read(body,{}).get('messages',[]))>=turn,'Fallback completion did not persist')
                        f.check(f'{label} turn{turn} uses and saves the effective canonical fallback',picker.Peer.requests[-1]['model']=='available' and chat['nativeProvider']=='custom')
                    f.check(label+' fallback leaves the global requested preference unchanged',prefs.read_bytes()==saved);f.shot('second-turn')
                finally:f.close()
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['requests']=[{'model':row.get('model')}for row in picker.Peer.requests];(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
