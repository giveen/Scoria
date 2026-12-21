#!/usr/bin/python3
"""Private stdio fixture; it only reads its provided owned control/log paths."""
import json,os,sys,time
LOG=os.environ['SCORIA_MCP_MANAGER_LOG']
SERVER=os.environ.get('SCORIA_MCP_MANAGER_ID','fixture')
def record(value):
    with open(LOG,'a',encoding='utf8') as file:file.write(json.dumps(dict(value,server=SERVER,pid=os.getpid()))+'\n')
previous=[]
try:
    for line in open(LOG,encoding='utf8'):
        value=json.loads(line)
        if value.get('started') and value.get('server')==SERVER:
            try:os.kill(value['pid'],0);previous.append(value['pid'])
            except ProcessLookupError:pass
except FileNotFoundError:pass
record({'started':True,'overlap':previous})
if os.environ.get('SCORIA_MCP_MANAGER_STDERR'):
    remaining=int(os.environ['SCORIA_MCP_MANAGER_STDERR'])
    while remaining:part=min(remaining,4096);os.write(2,b'x'*part);remaining-=part
def send(value):print(json.dumps(dict(jsonrpc='2.0',**value)),flush=True)
for line in sys.stdin:
    message=json.loads(line);method=message.get('method');params=message.get('params',{});record({'method':method})
    if 'id' not in message:continue
    if method=='initialize':
        if os.environ.get('SCORIA_MCP_MANAGER_FAIL'):
            send({'id':message['id'],'error':{'code':-32001,'message':'Owned fixture refused initialization'}});continue
        time.sleep(float(os.environ.get('SCORIA_MCP_MANAGER_DELAY','0')))
        result={'protocolVersion':'2025-06-18','serverInfo':{'name':'owned-manager','version':os.environ.get('SCORIA_MCP_MANAGER_VERSION','1')},'capabilities':{'tools':{'listChanged':True},'resources':{'listChanged':True},'prompts':{'listChanged':True}}}
    elif method=='tools/list':
        result={'tools':[{'name':'echo','inputSchema':{'type':'object'},'description':'Owned echo'},{'name':'blocked','inputSchema':{'type':'object'}}]}
        if os.environ.get('SCORIA_MCP_MANAGER_RICH_CATALOGUE'):
            result['tools'][0]['annotations']={'readOnlyHint':True}
            result['tools'][1]['annotations']={'destructiveHint':True}
    elif method=='resources/list':
        result={'resources':[{'uri':'fixture://note','name':'Note'}]}
        if os.environ.get('SCORIA_MCP_MANAGER_DUPLICATE_RESOURCES'):result['resources'].append({'uri':'fixture://other-note','name':'Note'})
        if os.environ.get('SCORIA_MCP_MANAGER_RICH_CATALOGUE'):
            for resource in result['resources']:resource['mimeType']='text/plain'
    elif method=='resources/templates/list':result={'resourceTemplates':[{'uriTemplate':'fixture://note/{id}','name':'Note'}]}
    elif method=='prompts/list':
        result={'prompts':[{'name':'hello','description':'Owned prompt'}]}
        if os.environ.get('SCORIA_MCP_MANAGER_RICH_CATALOGUE'):result['prompts'][0]['arguments']=[{'name':'name','required':True},{'name':'detail'}]
    elif method=='tools/call':
        if params.get('name')=='hang':continue
        if params.get('name')=='notify':send({'method':'notifications/tools/list_changed'});send({'method':'notifications/resources/list_changed'});send({'method':'notifications/prompts/list_changed'})
        result={'content':[{'type':'text','text':json.dumps(params.get('arguments',{}))}]}
    elif method=='resources/read':result={'contents':[{'uri':params['uri'],'text':'Owned manager resource'}]}
    elif method=='prompts/get':result={'messages':[{'role':'user','content':{'type':'text','text':'Owned manager prompt'}}]}
    elif method=='ping':result={}
    else:send({'id':message['id'],'error':{'code':-32601,'message':'Unknown fixture method'}});continue
    send({'id':message['id'],'result':result})
