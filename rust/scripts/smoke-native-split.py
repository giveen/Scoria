#!/usr/bin/env python3
"""Physical GPUI input with concurrent turns, hide/show, and divider dragging."""
import importlib.util
import json
from pathlib import Path
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('capture_native', Path(__file__).with_name('capture-native.py'))
capture = importlib.util.module_from_spec(spec)
spec.loader.exec_module(capture)

class Peer(BaseHTTPRequestHandler):
    requests = []
    release = threading.Event()
    def log_message(self, *_): pass
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        self.requests.append(body)
        text = body['messages'][-1]['content']
        if text == 'Primary pending': self.release.wait(20)
        reply = json.dumps({'choices': [{'message': {'content': 'Finished: ' + text}, 'finish_reason': 'stop'}]}).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(reply)))
        self.end_headers()
        self.wfile.write(reply)

def wait(condition, label):
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if condition(): return
        time.sleep(.05)
    raise AssertionError(label)

def main():
    output = ROOT / 'rust/visual/native/split-smoke'
    output.mkdir(parents=True, exist_ok=True)
    report = {'checks': [], 'error': None}
    server = ThreadingHTTPServer(('127.0.0.1', 0), Peer)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with capture.NativeCapture(ROOT / 'rust/app/target/debug/scoria', output, software=True) as ui:
            report['binary_sha256'] = ui.binary_sha256
            profile = ui.temporary / 'profile'
            (profile / 'store/providers').mkdir(parents=True)
            (profile / 'store/native-preferences.json').write_text(json.dumps({'provider': 'custom', 'model': 'split-model', 'mode': 'ask'}))
            (profile / 'store/providers/custom.json').write_text(json.dumps({'id': 'custom', 'name': 'Split mock', 'base_url': f'http://127.0.0.1:{server.server_port}', 'model': 'split-model', 'kind': 'openai'}))
            process, window, log, _ = ui.open('basalt', 'empty', profile)
            controls_spec = importlib.util.spec_from_file_location('split_controls', Path(__file__).with_name('smoke-native-controls.py'))
            controls = importlib.util.module_from_spec(controls_spec); controls_spec.loader.exec_module(controls)
            def click(x, y):
                capture.run(['xdotool', 'mousemove', '--window', window, str(x), str(y), 'click', '1'], ui.env)
                time.sleep(.2)
            class FlowShim:
                def __init__(self): self.ui = ui
                def shot(self, name): return ui.shot(window, 'split-' + name)
                def click(self, x, y): click(x, y)
            flow = FlowShim()
            def send(x, y, text):
                click(x, y)
                capture.run(['xdotool', 'type', '--clearmodifiers', text], ui.env)
                capture.run(['xdotool', 'key', 'Return'], ui.env)
            def conversations():
                return [json.loads(path.read_text()) for path in (profile / 'store/chats').glob('*.json')]
            try:
                send(650, 482, 'Primary pending')
                wait(lambda: len(Peer.requests) == 1, 'Primary input did not reach model')
                click(1200, 32)
                ui.shot(window, 'split-concurrent-start')
                send(1000, 445, 'Secondary independent')
                wait(lambda: len(Peer.requests) == 2, 'Secondary input did not reach model while primary was busy')
                wait(lambda: any('Finished: Secondary independent' in json.dumps(c) for c in conversations()), 'Secondary turn did not finish independently')
                report['checks'].append('Two panes send concurrent turns with separate histories')
                assert Peer.requests[1]['messages'][-1]['content'] == 'Secondary independent'
                assert not any('Primary pending' in json.dumps(m) for m in Peer.requests[1]['messages'])
                click(1200, 32)
                Peer.release.set()
                wait(lambda: any('Finished: Primary pending' in json.dumps(c) for c in conversations()), 'Primary turn was lost when split closed')
                report['checks'].append('Closing split preserves the running primary turn and secondary conversation')
                click(1200, 32)
                time.sleep(.5)
                ui.shot(window, 'split-concurrent-completed')
                index = json.loads((profile / 'store/index.json').read_text())
                assert len(index['chats']) == 2
                assert all(c['model'] in ('split-model', 'custom:split-model') and c['nativeProvider'] == 'custom' for c in index['chats'])
                assert len(conversations()) == 2
                report['checks'].append('Both conversations and per-chat model settings persist without overwriting the index')
                capture.run(['xdotool', 'mousemove', '--window', window, '760', '400', 'mousedown', '1', 'mousemove', '--window', window, '650', '400', 'mouseup', '1'], ui.env)
                time.sleep(.4)
                ui.shot(window, 'split-resized')
                # Opening a chat already shown in the secondary pane must focus it.
                controls.click_word(flow, 'Secondary', max_x=240)
                capture.run(['xdotool', 'type', '--clearmodifiers', 'Secondary retained draft'], ui.env)
                # Same-chat selection must focus, preserving the unsent draft.
                controls.click_word(flow, 'Secondary', max_x=240)
                capture.run(['xdotool', 'key', 'ctrl+a', 'ctrl+x', 'ctrl+v', 'Return'], ui.env)
                wait(lambda:len(Peer.requests)==3, 'Existing-chat focus lost the draft or routed input to the other pane')
                assert Peer.requests[2]['messages'][-1]['content']=='Secondary retained draft'
                assert not any('Primary pending' in json.dumps(m) for m in Peer.requests[2]['messages'])
                time.sleep(.2)
                ui.shot(window, 'split-focused-existing')
                report['checks'].append('Existing-chat focus preserves the secondary draft and clipboard editing sends to its own history')
            finally:
                Peer.release.set()
                ui.close(process, window, log)
    except BaseException as error:
        report['error'] = repr(error)
        raise
    finally:
        Peer.release.set()
        server.shutdown()
        (output / 'report.json').write_text(json.dumps(report, indent=2) + '\n')

if __name__ == '__main__': main()
