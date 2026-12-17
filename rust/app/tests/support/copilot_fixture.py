#!/usr/bin/env python3
"""Owned official-CLI protocol fixture; never calls GitHub or touches CLI account files."""
import json,os,sys,time
from pathlib import Path
base=Path(__file__)
options=json.loads(base.with_suffix('.config.json').read_text())
log=base.with_suffix('.log.jsonl')
base.with_suffix('.pid').write_text(str(os.getpid()))
def record(value):
    with log.open('a') as stream:stream.write(json.dumps(dict(value or {},pid=os.getpid()))+'\n')
record({'args':sys.argv[1:],'token':os.environ.get('COPILOT_SDK_AUTH_TOKEN','') if os.environ.get('COPILOT_SDK_AUTH_TOKEN','').startswith('fixture-') else '', 'node_debug':bool(os.environ.get('NODE_DEBUG'))})
def send(message):
    body=json.dumps(message,ensure_ascii=False).encode();frame=f'Content-Length: {len(body)}\r\n\r\n'.encode()+body
    for at in range(0,len(frame),3):sys.stdout.buffer.write(frame[at:at+3]);sys.stdout.buffer.flush()
def read():
    headers={}
    while True:
        line=sys.stdin.buffer.readline()
        if not line:return None
        if line==b'\r\n':break
        key,value=line.decode().split(':',1);headers[key.lower()]=value.strip()
    return json.loads(sys.stdin.buffer.read(int(headers['content-length'])))
session='';create={};pending={};rounds=0
def event(kind,data):send({'jsonrpc':'2.0','method':'session.event','params':{'sessionId':session,'event':{'type':kind,'data':data}}})
def finish(text):
    event('assistant.message_delta',{'deltaContent':text})
    event('assistant.reasoning_delta',{'deltaContent':'Fixture reasoning'})
    event('assistant.message',{'content':text,'reasoningText':'Fixture reasoning'})
    event('assistant.usage',{'inputTokens':4,'outputTokens':3,'cacheReadTokens':2,'finishReason':options.get('finish','stop')})
    event('session.idle',{})
def tools():
    global rounds,pending
    rounds+=1;pending={}
    chosen=[options['tool_name']] if options.get('tool_name') in create['availableTools'] else create['availableTools'][:options.get('tool_count',1)]
    calls=[{'toolCallId':f'call-{rounds}-{k}','name':name,'arguments':options.get('tool_arguments',{'path':'fixture.txt'})} for k,name in enumerate(chosen)]
    event('assistant.message',{'content':'Starting fixture tool','toolRequests':calls})
    for call in calls:
        request=f"tool-v2-{call['toolCallId']}" if options.get('v2') else f"pending-{call['toolCallId']}"
        pending[request]=False
        params={'sessionId':session,'toolCallId':call['toolCallId'],'toolName':call['name'],'arguments':call['arguments'],'requestId':request,'hasHandler':True}
        if options.get('v2'):send({'jsonrpc':'2.0','id':request,'method':'tool.call','params':params})
        else:event('external_tool.requested',params)
    event('assistant.usage',{'inputTokens':2,'outputTokens':1})
    if options.get('early_complete'):
        event('external_tool.completed',{'requestId':next(iter(pending))})
def answered(request):
    if request not in pending:return
    pending[request]=True
    if all(pending.values()):
        if rounds<options.get('rounds',1):tools()
        else:finish('Completed fixture tool turn')
while True:
    message=read()
    if message is None:break
    record(message)
    method=message.get('method')
    if not method:
        answered(message.get('id'));continue
    if options.get('malformed'):
        sys.stdout.buffer.write(b'Content-Length: 999999999\r\n\r\n');sys.stdout.buffer.flush();time.sleep(60);continue
    if method==options.get('stall'):time.sleep(60);continue
    if method=='connect':
        if options.get('fallback'):send({'jsonrpc':'2.0','id':message['id'],'error':{'code':-32601,'message':'Method not found'}});continue
        result={}
    elif method=='auth.getStatus':
        if options.get('rpc_error'):send({'jsonrpc':'2.0','id':message['id'],'error':{'code':-32000,'message':'Rejected fixture-copilot-secret'}});continue
        result={'isAuthenticated':options.get('authenticated',True),'login':'fixture-user','authType':'user','host':'github.com','statusMessage':'CLI refused fixture-copilot-secret'}
    elif method=='models.list':result=options.get('models',{'models':[{'id':'gpt-fixture','name':'Fixture model','capabilities':{'supports':{'vision':True}}}]})
    elif method=='session.create':
        session=message['params']['sessionId'];create=message['params'];result={}
        if options.get('stop_read_after_create'):
            send({'jsonrpc':'2.0','id':message['id'],'result':result});time.sleep(60);continue
    elif method=='session.send':
        if options.get('interleaved_ack'):event('assistant.message_delta',{'deltaContent':'Before ack. '})
        send({'jsonrpc':'2.0','id':message['id'],'result':{}})
        if options.get('stream_stall'):event('assistant.message_delta',{'deltaContent':'Waiting for cancel'});continue
        if options.get('session_error'):event('session.error',{'message':'fixture session rejected'});continue
        if options.get('permissions'):
            for name in ['unoffered_shell',*create['availableTools'][:1]]:
                send({'jsonrpc':'2.0','id':'permission-'+name,'method':'permission.request','params':{'sessionId':session,'permissionRequest':{'toolName':name}}});record(read())
            send({'jsonrpc':'2.0','id':'unoffered-call','method':'tool.call','params':{'sessionId':session,'toolCallId':'unoffered','toolName':'unoffered_shell','arguments':{'command':'must not run'}}});record(read())
        if options.get('finish_after_summary') and 'Disposable summary' in create.get('systemMessage',{}).get('content',''):finish('Completed after compacted context')
        elif create['availableTools']:tools()
        else:finish('' if options.get('empty_summary') else 'Disposable summary' if options.get('summary') else 'Fixture plain reply')
        continue
    elif method=='session.tools.handlePendingToolCall':
        send({'jsonrpc':'2.0','id':message['id'],'result':{}});answered(message['params']['requestId']);continue
    else:result={}
    if options.get('server_request') and method=='auth.getStatus':
        send({'jsonrpc':'2.0','id':'untrusted','method':'terminal/execute','params':{'command':'must not run'}})
        record(read())
    send({'jsonrpc':'2.0','method':'unrelated.notice','params':{'text':'✓ fragmented UTF-8'}})
    send({'jsonrpc':'2.0','id':message['id'],'result':result})
