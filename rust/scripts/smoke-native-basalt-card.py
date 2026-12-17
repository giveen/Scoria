#!/usr/bin/env python3
"""Basalt card interactions use an owned HTTP peer and a sleeping mock child only."""
import importlib.util,json,os,sys,threading,time
from pathlib import Path
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('basalt_controls',Path(__file__).with_name('smoke-native-controls.py'))
controls=importlib.util.module_from_spec(spec);spec.loader.exec_module(controls);state=controls.state
class Peer(BaseHTTPRequestHandler):
    seen=[];loaded={'owned-loaded':True,'owned-unloaded':False};hold_load=False;held_started=threading.Event();release=threading.Event()
    def log_message(self,*_):pass
    def reply(self,status,body,kind='application/json'):
        data=body.encode()if isinstance(body,str)else json.dumps(body).encode();self.send_response(status);self.send_header('Content-Type',kind);self.send_header('Content-Length',str(len(data)));self.end_headers()
        try:self.wfile.write(data)
        except(BrokenPipeError,ConnectionResetError):pass
    def do_GET(self):
        Peer.seen.append({'method':'GET','path':self.path})
        if self.path=='/v1/models':self.reply(200,{'data':[{'id':'owned-basalt','context_length':0,'capabilities':{'vision':True,'trained_for_tool_use':True}}]})
        elif self.path=='/v1/status':self.reply(200,{'models':[{'id':name,'status':{'value':'loaded'if loaded else'unloaded'}}for name,loaded in self.loaded.items()]+[{'id':'owned-loading','status':{'value':'loading'}}]})
        elif self.path.startswith('/metrics?'):self.reply(200,'\n'.join(f'{key} {value}'for key,value in {'basalt_decode_tokens_per_second':127.5,'basalt_prefill_tokens_per_second':2400,'basalt_requests_running':2,'basalt_requests_waiting':1,'basalt_prompt_tokens_total':20000,'basalt_generation_tokens_total':3000,'basalt_prefix_cache_hit_tokens_total':5000,'basalt_conversation_cache_parked':4,'basalt_conversation_cache_bytes':2147483648,'basalt_gpu_memory_used_bytes':8589934592,'basalt_gpu_memory_total_bytes':17179869184,'basalt_gpu_utilization_ratio':.875,'basalt_gpu_temperature_celsius':60.5,'basalt_gpu_power_watts':345.5,'basalt_ram_used_bytes':1073741824,'basalt_ram_total_bytes':4294967296,'basalt_time_to_first_token_seconds_count':2,'basalt_time_to_first_token_seconds_sum':.5}.items()),'text/plain')
        else:self.reply(404,{})
    def do_POST(self):
        body=json.loads(self.rfile.read(int(self.headers['Content-Length'])));Peer.seen.append({'method':'POST','path':self.path,'body':body})
        if self.path=='/v1/load'and body.get('model')=='owned-loaded'and self.hold_load:self.held_started.set();self.release.wait(120)
        if self.path in ['/v1/load','/v1/unload']:self.loaded[body.get('model')]=self.path.endswith('/load');self.reply(200,{'status':'owned-model-updated'})
        elif self.path=='/v1/vram':self.reply(200,{'status':'owned-reserve-updated'})
        else:self.reply(404,{})
def alive(pid):
    try:os.kill(pid,0);return True
    except ProcessLookupError:return False
def scroll(f,direction,count=12):
    state.capture.run(['xdotool','mousemove','--window',f.window,'970','650','click','--repeat',str(count),'--delay','15','5'if direction=='down'else'4'],f.ui.env);time.sleep(.4)
def main():
    output=ROOT/'rust/visual/native/basalt-card-smoke';output.mkdir(parents=True,exist_ok=True);report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer);threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with state.capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True)as ui:
            report['binary_sha256']=ui.binary_sha256;profile=ui.temporary/'basalt-card';store=profile/'store';(store/'providers').mkdir(parents=True)
            for name in ['quick','awake','notify']:(profile/(name+'.json')).write_text('{"on":false}')
            engine=ui.temporary/'owned-engine';(engine/'bin').mkdir(parents=True);pidfile=engine/'owned.pid';binary=engine/'bin/basalt';binary.write_text(f'#!{sys.executable}\nimport os,time\nfrom pathlib import Path\nPath({str(pidfile)!r}).write_text(str(os.getpid()))\nprint("OWNED_BASALT_CHILD_READY",flush=True)\ntime.sleep(120)\n');binary.chmod(0o700)
            configs=[]
            for name,context in [('Alpha.json',262144),('Beta.json',524288)]:
                config=engine/name;config.write_text(json.dumps({'server':{'host':'127.0.0.1','port':server.server_port},'models':[{'id':'owned-basalt','max-context':context}]}));configs.append(config)
            (store/'basalt.json').write_text(json.dumps({'dir':str(engine),'config':str(configs[0])}));(store/'providers/basalt.json').write_text(json.dumps({'id':'basalt','name':'Basalt','kind':'openai','base_url':f'http://127.0.0.1:{server.server_port}','model':'','opaqueProviderField':True}));(store/'native-provider-hand.json').write_text('{"basalt":{"names":"","context":""}}');prefs=store/'native-preferences.json';prefs.write_text('{"provider":"custom","model":"custom:retained-choice"}');saved=prefs.read_bytes()
            report['fixture']={'dir':str(engine),'config':str(configs[0]),'address':f'http://127.0.0.1:{server.server_port}','port':server.server_port}
            f=state.Flow(ui,report,'basalt-card').start('provider-basalt',profile)
            try:
                f.shot('initial');scroll(f,'down');f.shot('middle');scroll(f,'down');f.shot('bottom')
                if '--probe'in sys.argv:return
                state.wait(lambda:any(model.get('context')==262144 for model in state.read(store/'native-models.json',[])),'Selected engine config did not provide its model context');f.check('Selected engine config supplies the missing server context',True)
                state.wait(lambda:any(row['path'].startswith('/metrics?')for row in Peer.seen),'Telemetry never reached owned peer');f.expect_text('127.5','Actual Prometheus decode throughput appears in the card');f.expect_text('25% hit','Source cache-hit presentation is rendered');f.shot('live-telemetry')
                scroll(f,'down');f.expect_text('owned-loaded','Server status exposes actual model controls');f.shot('model-controls')
                # Source order: loaded, unloaded, loading. Only the first two have live actions.
                x,y=controls.word_point(f,'Unload',min_x=650);f.click(x,y);state.wait(lambda:any(row.get('path')=='/v1/unload'and row.get('body',{}).get('model')=='owned-loaded'for row in Peer.seen),'Unload did not name its server model');f.check('Unload targets the named server model',Peer.loaded['owned-loaded']is False)
                state.wait(lambda:len([row for row in Peer.seen if row['path']=='/v1/status'])>=2,'Status did not refresh after model action');f.shot('after-unload')
                controls.click_word(f,'Load',last=True,min_x=650);state.wait(lambda:any(row.get('path')=='/v1/load'and row.get('body',{}).get('model')=='owned-unloaded'for row in Peer.seen),'Load did not name its server model');f.check('Load targets a named unloaded model without restarting the engine',Peer.loaded['owned-unloaded']is True)
                # The reserve field is immediately below the server list.
                _,y=controls.word_point(f,'reserve',last=True,min_x=650);f.replace(820,y+40,'4096');controls.click_word(f,'Apply',min_x=650);state.wait(lambda:any(row.get('path')=='/v1/vram'and row.get('body',{}).get('reserve_mib')==4096 for row in Peer.seen),'Reserve did not reach owned peer');f.check('VRAM reserve sends MiB to the owned management API',True);f.shot('reserve-applied')
                count=len([row for row in Peer.seen if row['method']=='POST']);f.replace(820,y+40,'bad');controls.click_word(f,'Apply',min_x=650);f.expect_text('invalid-vram','Invalid reserve is visible without a management request');f.check('Invalid VRAM input makes no request',len([row for row in Peer.seen if row['method']=='POST'])==count)
                Peer.hold_load=True;controls.click_word(f,'Load',min_x=650);state.wait(Peer.held_started.is_set,'Owned held model request did not start');f.check('A pending named-model request has an independent operation owner',True)
                f.keys('Escape');time.sleep(3.2);count=len(Peer.seen);time.sleep(2.3);f.check('Closing the settings card stops background management polling',len(Peer.seen)==count);f.click(84,808);controls.click_word(f,'Providers',min_x=260);controls.click_word(f,'Basalt',min_x=430)
                scroll(f,'up');scroll(f,'up');scroll(f,'up');_,config_y=controls.word_point(f,'file',min_x=430);f.click(820,config_y);f.shot('config-options');f.click(840,config_y+120);state.wait(lambda:state.read(store/'basalt.json')['config']==str(configs[1]),'Config selection did not persist');f.check('Selecting another scanned config updates the actual engine configuration',True);state.wait(lambda:any(model.get('context')==524288 for model in state.read(store/'native-models.json',[])),'Updated config context did not reach the model catalogue');f.check('Config context changes refresh the actual model metadata',True)
                controls.click_word(f,'Launch',min_x=650);state.wait(pidfile.exists,'Owned child was not launched');pid=int(pidfile.read_text());f.expect_text('Running','Owned readiness probe changes the engine badge');f.check('Launch owns only the mock child',alive(pid));f.shot('running');controls.click_word(f,'Logs',min_x=650);scroll(f,'down',3);f.expect_text('OWNED_BASALT_CHILD_READY','Live owned child logs are expandable');controls.click_word(f,'Stop',min_x=650);state.wait(lambda:not alive(pid),'Owned child survived Stop');f.check('Stop reaps the child launched by this profile while a model request is stalled',not Peer.release.is_set())
                controls.click_word(f,'Launch',min_x=650);state.wait(lambda:pidfile.exists()and int(pidfile.read_text())!=pid,'Second owned launch did not start');pid=int(pidfile.read_text());f.keys('ctrl+q');state.wait(lambda:not alive(pid),'Owned child survived application quit');f.check('Application quit reaps its owned engine child',True)
                f.check('Basalt controls preserve global chat choice and opaque profile fields',prefs.read_bytes()==saved and state.read(store/'providers/basalt.json')['opaqueProviderField']is True)
            finally:
                Peer.release.set()
                if f.process and f.process.poll()is None:
                    try:f.keys('ctrl+q')
                    except BaseException:pass
                f.close()
                if pidfile.exists():
                    pid=int(pidfile.read_text());cmd=Path(f'/proc/{pid}/cmdline')
                    if cmd.exists()and str(binary).encode()in cmd.read_bytes().split(b'\0'):os.kill(pid,15)
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();report['requests']=Peer.seen;(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')
if __name__=='__main__':main()
