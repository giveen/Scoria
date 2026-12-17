"""Owned loopback legacy MCP peer; no host accounts, command tools, or network calls."""
import json, os, queue, sys, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit, parse_qs
from mcp_server import record, respond

messages = queue.Queue()
sequence = 0
def emit(message):
    global sequence
    sequence += 1
    messages.put(f'id: owned-{sequence}\nevent: message\ndata: {json.dumps(message, ensure_ascii=False)}\n\n'.encode())

class Handler(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *_args): pass
    def reply(self, status, body=b''):
        self.send_response(status); self.send_header('Content-Length', str(len(body)))
        self.send_header('Connection', 'close'); self.end_headers(); self.wfile.write(body)
    def do_GET(self):
        record({'http':'GET','path':self.path,'token':self.headers.get('X-Fixture-Token'),'accept':self.headers.get('Accept'),'last_id':self.headers.get('Last-Event-ID')})
        if self.path.startswith('/redirect'):
            self.send_response(302); self.send_header('Location','http://127.0.0.1:1/no-header-export'); self.send_header('Content-Length','0'); self.end_headers(); return
        self.send_response(200); self.send_header('Content-Type','text/event-stream; charset=utf-8'); self.send_header('Connection','close'); self.end_headers()
        time.sleep(float(os.environ.get('SCORIA_MCP_SSE_ENDPOINT_DELAY','0')))
        target = 'http://127.0.0.1:1/no-header-export' if self.path.startswith('/cross-endpoint') else '/messages?session=owned'
        retry = os.environ.get('SCORIA_MCP_SSE_RETRY','25')
        self.wfile.write(f'\ufeff:owned\r\nretry: {retry}\r\nevent: endpoint\r\ndata: {target}\r\n\r\n'.encode()); self.wfile.flush()
        try:
            while True:
                try: event = messages.get(timeout=.1)
                except queue.Empty: event = b':keepalive\n\n'
                if event is None: break
                # Split actual multi-byte Unicode and CRLF boundaries across socket writes.
                for start in range(0,len(event),7): self.wfile.write(event[start:start+7]); self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError): pass
        finally: record({'stream_closed':True})
    def do_POST(self):
        length = int(self.headers.get('Content-Length','0'))
        if length > 2*1024*1024: self.reply(413); return
        message = json.loads(self.rfile.read(length))
        record({'http':'POST','path':self.path,'method':message.get('method'),'token':self.headers.get('X-Fixture-Token'),'protocol':self.headers.get('Mcp-Protocol-Version'),'params':message.get('params')})
        if self.path != '/messages?session=owned': self.reply(404); return
        self.reply(202)
        if message.get('method') == 'tools/call' and message.get('params',{}).get('name') == 'reconnect':
            messages.put(None); emit({'jsonrpc':'2.0','id':message['id'],'result':{'content':[{'type':'text','text':'resumed'}]}}); return
        if message.get('method') == 'tools/call' and message.get('params',{}).get('name') == 'echo':
            messages.put(b'data: not-json\n\ndata: {"not":"a JSON-RPC message"}\n\n')
        response = respond(message, emit)
        if response is not None: emit(response)

if __name__ == '__main__':
    server = ThreadingHTTPServer(('127.0.0.1',0),Handler)
    with open(sys.argv[1],'w',encoding='utf-8') as stream: stream.write(str(server.server_port))
    server.serve_forever()
