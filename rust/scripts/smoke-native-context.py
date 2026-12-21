#!/usr/bin/env python3
"""Physical global Settings files, cached payloads, model delivery and removal."""
import importlib.util
import json
from pathlib import Path
import threading
import time
from http.server import ThreadingHTTPServer
from PIL import Image

ROOT = Path(__file__).resolve().parents[2]


def module(name, filename):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(filename))
    value = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(value)
    return value


a = module('context_attachments', 'smoke-native-attachments.py')
c = module('context_controls', 'smoke-native-controls.py')


def read(path, default=None):
    try:
        return json.loads(path.read_text())
    except FileNotFoundError:
        return default


def main():
    output = ROOT / 'rust/visual/native/context-smoke'
    output.mkdir(parents=True, exist_ok=True)
    report = {'checks': [], 'error': None}
    a.Peer.requests = []
    peer = ThreadingHTTPServer(('127.0.0.1', 0), a.Peer)
    threading.Thread(target=peer.serve_forever, daemon=True).start()
    try:
        with a.capture.NativeCapture(ROOT / 'rust/app/target/debug/scoria', output, software=True) as ui:
            report['binary_sha256'] = ui.binary_sha256
            f = a.Smoke(ui, report)
            try:
                f.isolate_portals()
                profile = ui.temporary / 'profile'
                workspace = ui.temporary / 'workspace'
                workspace.mkdir()
                files = ui.temporary / 'files'
                files.mkdir()
                document = files / 'standing-context.txt'
                sentinel = 'GLOBAL_CONTEXT_FILE_SENTINEL_2026'
                document.write_text(sentinel)
                picture = files / 'standing-picture.png'
                Image.new('RGB', (96, 64), '#ff7a3d').save(picture)
                store = profile / 'store'
                (store / 'providers').mkdir(parents=True)
                (store / 'native-preferences.json').write_text(json.dumps({'provider': 'custom', 'model': 'context-model', 'workspace': str(workspace), 'mode': 'ask'}))
                (store / 'providers/custom.json').write_text(json.dumps({'id': 'custom', 'name': 'Context mock', 'base_url': f'http://127.0.0.1:{peer.server_port}', 'model': 'context-model', 'kind': 'openai'}))
                f.start(profile)
                f.click(70, 808)
                f.click(650, 540)
                f.text('GLOBAL_STANDING_INSTRUCTIONS_2026')
                a.wait(lambda: 'GLOBAL_STANDING_INSTRUCTIONS_2026' in read(store / 'context.json', {}).get('instructions', ''), 'Instructions did not save')
                a.capture.run(['xdotool', 'mousemove', '--window', f.window, '950', '650', 'click', '--repeat', '5', '--delay', '90', '5'], ui.env)
                time.sleep(.4)
                f.shot('settings-before-picker')
                c.click_word(f, 'drop')
                f.picker(document, open_picker=False)
                a.wait(lambda: len(read(store / 'context.json', {}).get('files', [])) == 1, 'Global picker file did not persist')
                f.check('Real Settings picker caches a global text file', True)
                f.shot('settings-text-file')
                f.start_drag_source()
                f.drop([picture], y=470)
                a.wait(lambda: len(read(store / 'context.json', {}).get('files', [])) == 2, 'Global image drop did not persist')
                f.check('Physical Settings drop caches a global image', True)
                f.shot('settings-two-files')
                f.key('Escape')

                def send(text):
                    before = len(a.Peer.requests)
                    f.click(650, 482)
                    f.text(text)
                    f.key('Return')
                    a.wait(lambda: len(a.Peer.requests) > before, 'Global context send did not reach model')
                    a.wait(lambda: any('Native attachment answer' in p.read_text() for p in (store / 'chats').glob('*.json')), 'Answer did not save')
                    time.sleep(.4)
                    return a.Peer.requests[-1]

                request = send('Check global context')
                messages = request['messages']
                system = '\n'.join(m.get('content', '') for m in messages if m.get('role') == 'system')
                f.check('Standing instructions and cached file text reach model system', sentinel in system and 'GLOBAL_STANDING_INSTRUCTIONS_2026' in system)
                user = next(m for m in messages if m.get('role') == 'user')
                f.check('Cached global picture reaches first user request', any(p.get('type') == 'image_url' for p in user['content']))
                saved = '\n'.join(p.read_text() for p in (store / 'chats').glob('*.json'))
                f.check('Global file bytes stay out of saved chat messages', sentinel not in saved and 'data:image' not in saved)
                f.shot('global-context-answer')
                document.unlink()
                picture.unlink()
                f.restart(profile)
                f.key('ctrl+n')
                request = send('Check cached context after restart')
                f.check('Restart sends cached text after original files are deleted', sentinel in json.dumps(request))
                f.check('Restart sends cached image after original files are deleted', 'data:image/png;base64,' in json.dumps(request))
                f.click(70, 808)
                a.capture.run(['xdotool', 'mousemove', '--window', f.window, '950', '650', 'click', '--repeat', '5', '--delay', '90', '5'], ui.env)
                time.sleep(.4)
                f.shot('settings-before-removal')
                # Remove the first displayed row twice; the second moves into its place.
                f.click(970, 414)
                a.wait(lambda: len(read(store / 'context.json', {}).get('files', [])) == 1, 'First remove did not persist')
                f.click(970, 414)
                a.wait(lambda: not read(store / 'context.json', {}).get('files'), 'Second remove did not persist')
                f.check('Physical remove buttons delete global metadata and cached payloads', not list((store / 'context').glob('*.json')))
                f.shot('settings-files-removed')
                f.key('Escape')
                f.key('ctrl+n')
                request = send('Check removed context')
                f.check('Removed files stay out of later model requests', sentinel not in json.dumps(request) and 'data:image' not in json.dumps(request))
            finally:
                f.cleanup()
    except BaseException as error:
        report['error'] = repr(error)
        raise
    finally:
        peer.shutdown()
        (output / 'report.json').write_text(json.dumps(report, indent=2) + '\n')


if __name__ == '__main__':
    main()
