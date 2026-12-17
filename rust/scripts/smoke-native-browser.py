#!/usr/bin/env python3
"""Drive the GPUI browser controls and its displayed web page with real mouse/keys."""
import importlib.util
import json
from pathlib import Path
import threading
import time
from http.server import BaseHTTPRequestHandler,ThreadingHTTPServer
from PIL import Image

ROOT=Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('capture_native',Path(__file__).with_name('capture-native.py'))
capture=importlib.util.module_from_spec(spec);spec.loader.exec_module(capture)

class Peer(BaseHTTPRequestHandler):
    submitted=[]
    def log_message(self,*_):pass
    def do_POST(self):
        self.submitted.append(self.rfile.read(int(self.headers['Content-Length'])).decode())
        self.send_response(200);self.end_headers()
    def do_GET(self):
        body=b'''<!doctype html><meta charset="UTF-8"><title>Native browser UI fixture</title><style>body{margin:40px;font:24px sans-serif;background:#fafafa}input{display:block;background:rgb(30,210,230);width:400px;height:60px;font:24px sans-serif}button{margin-top:25px;display:block;background:rgb(20,210,50);border:0;width:300px;height:70px;font:24px sans-serif}h1{color:#242424}</style><h1>Actual web content in GPUI</h1><input id="text" aria-label="Fixture text"><button onclick="fetch('/submit',{method:'POST',body:document.querySelector('input').value});this.textContent='Submitted'">Submit fixture</button>'''
        self.send_response(200);self.send_header('Content-Type','text/html');self.send_header('Content-Length',str(len(body)));self.end_headers();self.wfile.write(body)

def wait(condition,label):
    deadline=time.monotonic()+20
    while time.monotonic()<deadline:
        if condition():return
        time.sleep(.1)
    raise AssertionError(label)

def main():
    output=ROOT/'rust/visual/native/browser-smoke';output.mkdir(parents=True,exist_ok=True)
    report={'checks':[],'error':None};server=ThreadingHTTPServer(('127.0.0.1',0),Peer)
    threading.Thread(target=server.serve_forever,daemon=True).start()
    try:
        with capture.NativeCapture(ROOT/'rust/app/target/debug/scoria',output,software=True) as ui:
            report['binary_sha256']=ui.binary_sha256
            process,window,log,profile=ui.open('basalt','empty')
            def click(x,y):capture.run(['xdotool','mousemove','--window',window,str(x),str(y),'click','1'],ui.env);time.sleep(.2)
            def colored_point(kind):
                ui.shot(window,'browser-live')
                with Image.open(output/'gpui-browser-live.png') as shot:
                    pixels=shot.convert('RGB');points=[]
                    for y in range(130,800):
                        for x in range(250,1260):
                            r,g,b=pixels.getpixel((x,y))
                            if (kind=='input' and b>180 and g>170 and r<70) or (kind=='button' and g>170 and r<70 and b<100):points.append((x,y))
                    if not points:return None
                    return ((min(p[0] for p in points)+max(p[0] for p in points))//2,(min(p[1] for p in points)+max(p[1] for p in points))//2)
            try:
                click(1245,32)
                time.sleep(.5);ui.shot(window,'browser-empty')
                click(700,77)
                capture.run(['xdotool','type','--clearmodifiers',f'http://127.0.0.1:{server.server_port}/'],ui.env)
                capture.run(['xdotool','key','Return'],ui.env)
                wait(lambda:colored_point('input') is not None,'Native address entry did not render the local fixture')
                report['checks'].append('Physical address entry navigates a real isolated Chrome tab displayed inside GPUI')
                click(*colored_point('input'))
                capture.run(['xdotool','type','--clearmodifiers','--delay','5','Browser native typing'],ui.env)
                time.sleep(1)
                click(*colored_point('button'))
                wait(lambda:bool(Peer.submitted),'Physical web-page click never reached the fixture server')
                assert Peer.submitted[-1]=='Browser native typing',Peer.submitted
                report['checks'].append('Physical page input and click reach the actual DOM without losing queued keystrokes')
                ui.shot(window,'browser-submitted')
            finally:ui.close(process,window,log)
    except BaseException as error:report['error']=repr(error);raise
    finally:server.shutdown();(output/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':main()
