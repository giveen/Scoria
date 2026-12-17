#!/usr/bin/env python3
import json,sys,os,time,threading,struct,zlib,base64
from pathlib import Path
root=Path(__file__).parent
config=json.loads(Path(__file__).with_suffix('.config.json').read_text())
lock=threading.Lock()
sessions=0
authenticated=False
cwd_by_session={}
def picture():
    def chunk(kind,data):return struct.pack('!I',len(data))+kind+data+struct.pack('!I',zlib.crc32(kind+data)&0xffffffff)
    data=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('!IIBBBBB',32,32,8,6,0,0,0))+chunk(b'IDAT',zlib.compress((b'\0'+bytes([255,115,64,255])*32)*32))+chunk(b'IEND',b'')
    return base64.b64encode(data).decode()
def log(value):
    with lock:
        with open(root/'agy.log.jsonl','a') as out: out.write(json.dumps(value)+'\n')
def emit(value):
    with lock:
        sys.stdout.write(json.dumps(value)+'\n');sys.stdout.flush()
def update(sid,event,**kw): emit({'jsonrpc':'2.0','method':'session/update','params':{'sessionId':sid,'update':{'sessionUpdate':event,**kw}}})
def offer(sid): return {'sessionId':sid,'models':{'availableModels':[{'modelId':'fixture-model','name':'Fixture'}]},'configOptions':[{'id':'thinking','options':[{'value':'High'}]}], '_meta':{'antigravity':{'tier':config.get('tier')}}}
log({'spawn':sys.argv[1:],'pid':os.getpid()})
if sys.argv[1:] != ['acp']:
    print('fixture-model Fixture' if sys.argv[1:] == ['models'] else 'Fixture\tDaily\t75%\t2027-01-01T00:00:00Z');sys.exit()
def delayed_probe(sid):
    time.sleep(.08)
    update(sid,'usage_update',size=config.get('context',12345))
    update(sid,'available_commands_update',availableCommands=[{'name':'fixture','description':'Fixture command'}])
for line in sys.stdin:
    try: request=json.loads(line)
    except Exception: continue
    log(request)
    config=json.loads(Path(__file__).with_suffix('.config.json').read_text())
    if 'method' not in request: continue
    method=request['method'];params=request.get('params',{});rid=request.get('id')
    if config.get('stallMethod')==method:continue
    answer={}
    if method == 'initialize': answer={'protocolVersion':1,'_meta':{'antigravity':{'systemPrompt':{'append':True}}}}
    elif method == 'session/new':
        if config.get('notLoggedIn') and not authenticated:
            emit({'jsonrpc':'2.0','id':rid,'error':{'code':-32000,'message':'Authentication required'}});continue
        sessions+=1;sid='fixture-'+str(sessions);answer=offer(sid)
        cwd_by_session[sid]=params['cwd']
        threading.Thread(target=delayed_probe,args=(sid,),daemon=True).start()
    elif method == 'session/resume':
        if config.get('resumeRefused'): emit({'jsonrpc':'2.0','id':rid,'error':{'code':-32602,'message':'Cannot resume'}});continue
        answer=offer(params['sessionId'])
    elif method == 'authenticate' and config.get('authError'):
        emit({'jsonrpc':'2.0','id':rid,'error':{'code':-32000,'message':'Authentication refused '+params.get('_meta',{}).get('apiKey','')}});continue
    elif method == 'authenticate':
        authenticated=True
        if config.get('authDelayMs'):
            time.sleep(config['authDelayMs']/1000)
            log({'authFinished':rid})
    elif method == 'session/prompt':
        sid=params['sessionId']
        if config.get('images'):
            png=picture()
            update(sid,'agent_message_chunk',content={'type':'image','mimeType':'image/png','data':png})
        for image in config.get('imageUpdates',[]):
            update(sid,'agent_message_chunk',content={'type':'image','mimeType':'image/png','data':image})
        update(sid,'agent_thought_chunk',content={'type':'text','text':'Thinking'})
        update(sid,'usage_update',used=321,size=config.get('context',12345))
        if config.get('permission'):
            emit({'jsonrpc':'2.0','id':'permission-'+str(rid),'method':'session/request_permission','params':{'sessionId':sid,'options':[{'optionId':'deny','kind':'reject_once'},{'optionId':'once','kind':'allow_once'}]}})
            emit({'jsonrpc':'2.0','id':'orphan-'+str(rid),'method':'session/request_permission','params':{'sessionId':'no-live-session','options':[{'optionId':'once','kind':'allow_once'}]}})
            emit({'jsonrpc':'2.0','id':'unknown-'+str(rid),'method':'fs/read_text_file','params':{'sessionId':sid,'path':'/never-read'}})
        update(sid,'tool_call',name='fixture-tool',title='Fixture harness tool',kind='read',status='completed')
        update(sid,'agent_message_chunk',content={'type':'text','text':'Fixture reply'})
        if config.get('stalled'): continue
        if config.get('promptError'):
            emit({'jsonrpc':'2.0','id':rid,'error':{'code':-32001,'message':'Uncertain prompt failure'}});continue
        answer={'stopReason':config.get('stopReason','end_turn')}
    if rid is not None: emit({'jsonrpc':'2.0','id':rid,'result':answer})
