#!/usr/bin/env python3
"""Actual Source/native rendered proof observations using owned profiles and loopback pages."""
import base64, hashlib, http.server, io, json, os, pathlib, shutil, socket, subprocess, tempfile, threading, time
from PIL import Image
ROOT=pathlib.Path(__file__).resolve().parents[2]
BINARY=pathlib.Path(os.environ.get('SCORIA_PROOF_BINARY',ROOT/'rust/app/target/debug/examples/proof-glimpse-fixture')).resolve()
OUTPUT=pathlib.Path(os.environ.get('SCORIA_PROOF_OUTPUT',ROOT/'rust/visual/native/plan-proof-glimpse')).resolve()
OUTPUT.mkdir(parents=True,exist_ok=True)
checks=[]
def check(name,condition,details=None):
    checks.append({'name':name,'passed':bool(condition),'details':details})
    if not condition:raise AssertionError(name+': '+str(details))
class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self,*_):pass
    def do_GET(self):
        self.server.requests.append(self.path)
        if self.path=='/stall':time.sleep(4)
        if self.path=='/payload':
            body=b'owned-download-proof';self.send_response(200);self.send_header('Content-Type','application/octet-stream');self.send_header('Content-Disposition','attachment; filename="proof-download.bin"');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body);return
        status=503 if self.path=='/failure' else 200
        if self.path=='/redirect':
            self.send_response(302);self.send_header('Location',self.server.denied+'/escape');self.end_headers();return
        action=("window.open('"+self.server.denied+"/popup','_blank');" if self.path=='/popup' else "const a=document.createElement('a');a.href='/payload';a.download='proof-download.bin';document.body.append(a);a.click();" if self.path=='/download' else '')
        body=('''<!doctype html><meta charset="utf-8"><title>Owned proof fixture</title><style>body{margin:0;background:rgb(210,220,230);color:black;font:24px sans-serif}@media(prefers-color-scheme:dark){body{background:rgb(20,30,40);color:white}}</style><h1>Owned proof preview</h1><script>console.error('fixture console');'''+action+'''</script>''').encode()
        self.send_response(status);self.send_header('Content-Type','text/html; charset=utf-8');self.send_header('Content-Length',str(len(body)));self.end_headers()
        try:self.wfile.write(body)
        except (BrokenPipeError,ConnectionResetError):pass
def server(host):
    value=http.server.ThreadingHTTPServer((host,0),Handler);value.daemon_threads=False;value.requests=[];value.denied='';thread=threading.Thread(target=value.serve_forever);thread.start();return value,thread
def save_shots(prefix,result):
    dimensions=[]
    for n,shot in enumerate(result.get('shots',[])):
        raw=base64.b64decode(shot['url'].split(',',1)[1],validate=True);image=Image.open(io.BytesIO(raw));dimensions.append(list(image.size));(OUTPUT/f'{prefix}-{n}.jpg').write_bytes(raw)
    return dimensions
def main():
    check('native fixture is a regular executable',BINARY.is_file() and os.access(BINARY,os.X_OK))
    chrome=next((shutil.which(x) for x in ['chromium','chromium-browser','google-chrome'] if shutil.which(x)),None)
    check('installed renderer selected with private profile',bool(chrome))
    temporary=tempfile.TemporaryDirectory(prefix='scoria-proof-glimpse-');owned=pathlib.Path(temporary.name);xvfb=None;servers=[]
    try:
        display_read,display_write=os.pipe();xvfb=subprocess.Popen(['Xvfb','-displayfd',str(display_write),'-screen','0','1600x1000x24','-nolisten','tcp'],pass_fds=(display_write,),stdout=subprocess.DEVNULL,stderr=subprocess.PIPE);os.close(display_write);display=os.read(display_read,30).decode().strip();os.close(display_read)
        env=os.environ.copy();env.update(DISPLAY=':'+display,HOME=str(owned/'home'),XDG_CONFIG_HOME=str(owned/'config'),XDG_CACHE_HOME=str(owned/'cache'),DBUS_SYSTEM_BUS_ADDRESS='unix:path='+str(owned/'no-system-bus'),DBUS_SESSION_BUS_ADDRESS='unix:path='+str(owned/'no-session-bus'),LIBGL_ALWAYS_SOFTWARE='1',SCORIA_PROOF_NO_SANDBOX='1',ELECTRON_DISABLE_SECURITY_WARNINGS='true');env.pop('WAYLAND_DISPLAY',None)
        for path in ['home','config','cache']:(owned/path).mkdir()
        main_server,main_thread=server('127.0.0.1');servers.append((main_server,main_thread));denied,denied_thread=server('127.0.0.2');servers.append((denied,denied_thread));main_server.denied=f'http://127.0.0.2:{denied.server_port}'
        address=f'http://127.0.0.1:{main_server.server_port}'
        results={}
        for name,route,shots in [('render','/',True),('failure','/failure',False),('popup','/popup',False),('download','/download',False),('redirect','/redirect',False)]:
            case=owned/name;case.mkdir();(case/'project').mkdir();(case/'private').mkdir();request={'url':address+route,'shots':shots};(case/'request.json').write_text(json.dumps(request))
            before=len(denied.requests)
            native=subprocess.run([str(BINARY)],input=json.dumps({'root':str(case),'executable':chrome,'noSandbox':True,'request':request}),text=True,capture_output=True,env=env,timeout=25);check(name+' native fixture completed',native.returncode==0,native.stderr[-2000:]);value=json.loads(native.stdout);results[name]={'native':value};check(name+' native private profile removed',value['profileRemoved']);check(name+' native denied navigation never contacted owned denied peer',len(denied.requests)==before,list(denied.requests))
            source=subprocess.run([str(ROOT/'node_modules/electron/dist/electron'),str(ROOT/'rust/scripts/proof-glimpse-source.cjs'),str(case),'--no-sandbox','--disable-gpu','--disable-dev-shm-usage','--force-device-scale-factor=1'],env=env,capture_output=True,text=True,timeout=25);check(name+' original fixture completed',source.returncode==0,source.stderr[-2000:]);original=json.loads((case/'source-result.json').read_text());results[name]['source']=original
            if name in ['render','failure','popup']:
                check(name+' Source/native ok+status match',(value['result']['ok'],value['result']['status'])==(original['ok'],original['status']),[value,original])
            if name=='render':
                check('render Source/native title matches',value['result']['title']==original['title']=='Owned proof fixture');check('render console observed',any('fixture console' in s for s in value['result']['errors']) and any('fixture console' in s for s in original['errors']))
                source_dimensions=save_shots('source',original);native_dimensions=save_shots('native',value['result']);check('four labeled Source/native shots',len(source_dimensions)==4 and [s['label'] for s in original['shots']]==[s['label'] for s in value['result']['shots']]);check('Source/native screenshot dimensions match',source_dimensions==native_dimensions==[[390,844],[390,844],[720,450],[720,450]], [source_dimensions,native_dimensions])
                check('owned fixture Source/native raw JPEGs match',all((OUTPUT/f'source-{n}.jpg').read_bytes()==(OUTPUT/f'native-{n}.jpg').read_bytes() for n in range(4)))
                colors=[Image.open(OUTPUT/f'native-{n}.jpg').getpixel((200,400)) for n in range(4)];check('actual light/dark rendering differs',sum(colors[0][:3])>sum(colors[1][:3])+200 and sum(colors[2][:3])>sum(colors[3][:3])+200,colors)
            if name=='download':check('Source/native download policy creates no offered file',not list(owned.rglob('proof-download.bin')))
        case=owned/'cancel';case.mkdir();(case/'project').mkdir();(case/'private').mkdir();start=time.monotonic();run=subprocess.run([str(BINARY)],input=json.dumps({'root':str(case),'executable':chrome,'noSandbox':True,'request':{'url':address+'/stall'},'cancelMs':250}),text=True,capture_output=True,env=env,timeout=8);value=json.loads(run.stdout);check('cancel stops owned renderer promptly',run.returncode==0 and time.monotonic()-start<3 and 'cancel' in value.get('error','').lower() and value['profileRemoved'],value)
        # Store JSON metadata without duplicating large data URLs; raw images stay unmodified.
        for value in results.values():
            for side in ['native','source']:
                result=value[side].get('result',value[side]);result['shots']=[{'label':s['label'],'sha256':hashlib.sha256(base64.b64decode(s['url'].split(',',1)[1])).hexdigest()} for s in result.get('shots',[])]
        return {'checks':checks,'results':results,'nativeBinarySha256':hashlib.sha256(BINARY.read_bytes()).hexdigest(),'sourceSha256':hashlib.sha256((ROOT/'desktop/proof.js').read_bytes()).hexdigest(),'error':None}
    finally:
        for item,thread in servers:item.shutdown();item.server_close();thread.join()
        if xvfb:xvfb.terminate();xvfb.wait(timeout=5)
        temporary.cleanup()
try:report=main()
except Exception as error:report={'checks':checks,'error':repr(error)}
(OUTPUT/'report.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps({'passed':sum(c['passed'] for c in checks),'checks':len(checks),'error':report['error']}));raise SystemExit(1 if report['error'] else 0)
