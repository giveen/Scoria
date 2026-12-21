#!/usr/bin/env python3
"""Real GPUI Ollama turns, context window, tool handoff and cancellation.

The HTTP peer and every filesystem effect belong to this disposable capture.
"""
import importlib.util
import json
import os
import shutil
import socket
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('served_controls', Path(__file__).with_name('smoke-native-commands.py'))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
state, controls = base.state, base.controls


class Peer(BaseHTTPRequestHandler):
    requests = []
    waiting = threading.Event()
    disconnected = threading.Event()

    def log_message(self, *args):
        pass

    def do_GET(self):
        body = json.dumps({'models': []}).encode()
        self.send_response(200 if self.path in ['/api/tags', '/api/ps'] else 404)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        Peer.requests.append({'path': self.path, 'body': body, 'authorization': self.headers.get('Authorization'), 'connection': self.headers.get('Connection')})
        if self.path != '/api/chat':
            self.send_error(404)
            return
        messages = body['messages']
        at = max(i for i, message in enumerate(messages) if message['role'] == 'user')
        text = str(messages[at]['content']).lower()
        if 'wait on' in text:
            Peer.waiting.set()
            self.connection.settimeout(.05)
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                try:
                    if not self.connection.recv(1):
                        Peer.disconnected.set()
                        return
                except socket.timeout:
                    pass
            raise AssertionError('The owned stalled Ollama request was not disconnected')
        if 'another' in text:
            message = {'content': 'Second owned Ollama reply'}
        elif 'after cancellation' in text:
            message = {'content': 'Ollama continues after cancellation'}
        elif any(message['role'] == 'tool' for message in messages[at + 1:]):
            message = {'content': 'Owned Ollama tool reply completed'}
        else:
            message = {'thinking': 'Owned reasoning before the tool', 'tool_calls': [{'function': {'name': 'write_file', 'arguments': {'path': 'owned-ollama.txt', 'content': 'Native Ollama fixture', 'description': 'Write one owned Ollama fixture'}}}]}
        reply = (json.dumps({'message': message}) + '\n' + json.dumps({'done': True, 'done_reason': 'stop', 'prompt_eval_count': 100, 'eval_count': 12}) + '\n').encode()
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'application/x-ndjson')
            self.send_header('Content-Length', str(len(reply)))
            self.send_header('Connection', 'close')
            self.end_headers()
            self.wfile.write(reply)
        except (BrokenPipeError, ConnectionResetError):
            pass


def main():
    output = ROOT / 'rust/visual/native/served-inference-smoke'
    output.mkdir(parents=True, exist_ok=True)
    report = {'checks': [], 'error': None}
    server = ThreadingHTTPServer(('127.0.0.1', 0), Peer)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix='scoria-served-binary-') as pinned:
            binary = Path(pinned) / 'scoria'
            shutil.copy2(Path(os.environ.get('SCORIA_SERVED_BINARY', ROOT / 'rust/app/target/debug/scoria')), binary)
            with state.capture.NativeCapture(binary, output, software=True) as ui:
                report['binary_sha256'] = ui.binary_sha256
                profile = ui.temporary / 'served-profile'
                store = profile / 'store'
                (store / 'providers').mkdir(parents=True)
                workspace = ui.temporary / 'workspace'
                workspace.mkdir()
                for name, value in [('awake', {'on': False, 'lid': False}), ('quick', {'on': False}), ('notify', {'on': False})]:
                    (profile / (name + '.json')).write_text(json.dumps(value))
                (store / 'native-preferences.json').write_text(json.dumps({'provider': 'local', 'model': 'local:owned-model', 'workspace': str(workspace), 'mode': 'ask'}))
                (store / 'providers/local.json').write_text(json.dumps({'id': 'local', 'name': 'Local', 'kind': 'openai', 'base_url': f'127.0.0.1:{server.server_port}', 'api_key': 'owned-local-must-not-send', 'model': 'owned-model'}))
                (store / 'native-models.json').write_text(json.dumps([{'id': 'local:owned-model', 'api': 'owned-model', 'provider': 'local', 'name': 'Owned Ollama', 'context': 131072, 'limit': 262144, 'output': 0, 'vision': True, 'tools': True, 'efforts': ['none', 'auto', 'on'], 'defaultEffort': 'auto', 'thinking': 'levels'}]))
                f = state.Flow(ui, report, 'served').start('empty', profile)
                try:
                    f.click(650, 482)
                    f.text('Native Ollama fixture')
                    f.keys('Return')
                    f.expect_text('Write one owned Ollama fixture', 'A real native Ollama function call reaches its original-purpose approval card')
                    record = state.read(store / 'index.json')['chats'][0]
                    cwd = Path(record['folder']) / (record.get('space') or '')
                    f.check('The bare local address is accepted before saving the turn', cwd.is_relative_to(workspace) and Peer.requests[0]['path'] == '/api/chat')
                    f.check('The selected app window reaches native Ollama num_ctx', Peer.requests[0]['body']['options']['num_ctx'] == 131072)
                    f.check('A local credential field is never sent as Authorization', all(request['authorization'] is None for request in Peer.requests))
                    f.check('The tool has no filesystem effect before native approval', not (cwd / 'owned-ollama.txt').exists())
                    f.shot('ollama-approval')
                    base.allow_once(f)
                    state.wait(lambda: (cwd / 'owned-ollama.txt').exists(), 'Approved Ollama tool did not run')
                    f.expect_text('Owned Ollama tool reply completed', 'The actual tool result resumes the same Ollama turn')
                    f.check('The approved file contains the exact owned tool bytes', (cwd / 'owned-ollama.txt').read_text() == 'Native Ollama fixture')
                    resumed = Peer.requests[1]['body']['messages']
                    f.check('Ollama tool replies use tool_name and object arguments', any(message.get('role') == 'tool' and message.get('tool_name') == 'write_file' for message in resumed) and any(isinstance(call['function']['arguments'], dict) for message in resumed for call in message.get('tool_calls', [])))
                    f.shot('ollama-complete')
                    controls.click_word(f, 'anything', min_x=400)
                    f.text('Another native Ollama fixture')
                    f.keys('Return')
                    f.expect_text('Second owned Ollama reply', 'A second native request succeeds after the prior connection closes')
                    f.check('Every request retains the selected input window and a fresh connection', all(request['body']['options']['num_ctx'] == 131072 and request['connection'].lower() == 'close' for request in Peer.requests))
                    f.shot('ollama-second-turn')
                    controls.click_word(f, 'anything', min_x=400)
                    f.text('Wait on an owned stalled Ollama request')
                    f.keys('Return')
                    state.wait(Peer.waiting.is_set, 'The stalled request did not reach its owned peer')
                    f.scroll('down', 20)
                    f.click(1058, 787)
                    state.wait(Peer.disconnected.is_set, 'Native Stop left the owned request connected')
                    f.expect_text('Request cancelled', 'The native Stop action cancels a model waiting for headers')
                    f.shot('ollama-cancelled')
                    controls.click_word(f, 'anything', min_x=400)
                    f.text('Continue after cancellation')
                    f.keys('Return')
                    f.scroll('down', 20)
                    f.expect_text('Ollama continues after cancellation', 'Cancellation leaves the next conversation turn usable')
                    f.check('The completed turn uses reported Ollama usage', any(message.get('usage', {}).get('total_tokens') == 112 for message in state.read(store / 'chats' / f"{record['id']}.json")['messages']))
                    report['wire'] = [{'path': request['path'], 'window': request['body'].get('options', {}).get('num_ctx'), 'authorization_sent': request['authorization'] is not None, 'connection': request['connection'], 'roles': [message['role'] for message in request['body']['messages']]} for request in Peer.requests]
                finally:
                    f.close()
    except BaseException as error:
        report['error'] = repr(error)
        raise
    finally:
        server.shutdown()
        (output / 'report.json').write_text(json.dumps(report, indent=2) + '\n')


if __name__ == '__main__':
    main()
