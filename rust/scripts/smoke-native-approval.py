#!/usr/bin/env python3
"""Real purpose cards, durable ASK grants, failure/retry and protected restart.

All effects are in an owned workspace; the provider is an owned loopback peer.
"""
import importlib.util
import json
import os
import re
import shutil
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('approval_commands', Path(__file__).with_name('smoke-native-commands.py'))
base = importlib.util.module_from_spec(spec)
spec.loader.exec_module(base)
state, controls = base.state, base.controls


class Peer(BaseHTTPRequestHandler):
    requests = []
    completed = 0

    def log_message(self, *args):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
        Peer.requests.append(body)
        messages = body['messages']
        at = max(i for i, message in enumerate(messages) if message['role'] == 'user')
        prompt = str(messages[at].get('content', ''))
        text = prompt.lower()
        if any(message['role'] == 'tool' for message in messages[at + 1:]):
            message, finish = {'content': 'Approval fixture reply completed'}, 'stop'
        else:
            name = 'run_bash'
            args = {'command': 'rm owned.txt', 'description': 'Inspect one owned fixture'}
            if 'edit the' in text:
                name = 'edit_file'
                args = {'path': 'owned.txt', 'old_string': 'old line\nold second line', 'new_string': 'new line\nnew second line', 'description': 'Update the owned fixture'}
            elif any(word in text for word in ['always fixture', 'repeat fixture', 'changed fixture']):
                args = {'command': 'printf grant >> always.txt' + (' ' if 'changed fixture' in text else ''), 'description': 'Save one owned fixture'}
            args.update({'approved': True, 'readOnly': True, 'mode': 'full'})
            message = {'content': '', 'tool_calls': [{'id': 'owned-approval', 'type': 'function', 'function': {'name': name, 'arguments': json.dumps(args)}}]}
            finish = 'tool_calls'
        reply = json.dumps({'choices': [{'message': message, 'finish_reason': finish}], 'usage': {'total_tokens': 3}}).encode()
        try:
            self.send_response(200)
            self.send_header('Content-Type', 'application/json')
            self.send_header('Content-Length', str(len(reply)))
            self.end_headers()
            self.wfile.write(reply)
            if finish == 'stop':
                Peer.completed += 1
        except (BrokenPipeError, ConnectionResetError):
            pass


def main():
    output = Path(os.environ.get('SCORIA_MENU_OUTPUT', ROOT / 'rust/visual/native/approval-smoke'))
    output.mkdir(parents=True, exist_ok=True)
    report = {'checks': [], 'error': None}
    server = ThreadingHTTPServer(('127.0.0.1', 0), Peer)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        with tempfile.TemporaryDirectory(prefix='scoria-approval-binary-') as pinned:
            binary = Path(pinned) / 'scoria'
            shutil.copy2(Path(os.environ.get('SCORIA_COMMAND_BINARY', ROOT / 'rust/app/target/debug/scoria')), binary)
            with state.capture.NativeCapture(binary, output, software=True) as ui:
                report['binary_sha256'] = ui.binary_sha256
                profile = ui.temporary / 'approval-profile'
                store = profile / 'store'
                (store / 'providers').mkdir(parents=True)
                workspace = ui.temporary / 'workspace'
                workspace.mkdir()
                (store / 'index.json').write_text(json.dumps({'version':1,'chats':[],'folders':[{'path':str(workspace),'name':'workspace','collapsed':False}],'home':{'collapsed':False}}))
                for name, value in [('awake', {'on': False, 'lid': False}), ('quick', {'on': False}), ('notify', {'on': False})]:
                    (profile / (name + '.json')).write_text(json.dumps(value))
                (store / 'native-preferences.json').write_text(json.dumps({'provider': 'custom', 'model': 'approval-fixture', 'workspace': str(workspace), 'mode': 'ask'}))
                (store / 'providers/custom.json').write_text(json.dumps({'id': 'custom', 'name': 'Owned approval peer', 'kind': 'openai', 'base_url': f'http://127.0.0.1:{server.server_port}', 'model': 'approval-fixture'}))
                f = state.Flow(ui, report, 'approval').start('empty', profile)
                chat = None

                def count():
                    return Peer.completed

                def send(text, first=False):
                    before = count()
                    if first:
                        controls.click_word(f, 'anything', min_x=400)
                    else:
                        controls.click_word(f, 'anything', min_x=400)
                    f.text(text)
                    f.keys('Return')
                    return before

                def finish(before):
                    state.wait(lambda: count() > before, 'Approval fixture turn did not complete')
                    f.scroll('down', 30)
                    f.expect_text('Approval fixture reply completed', 'A settled card resumes the real provider turn')

                def deny():
                    controls.click_word(f, 'Deny', last=True, min_x=400)

                def reset():
                    controls.open_chat_menu(f, chat.stem, row_word=record['title'].split()[0])
                    f.expect_text('Reset ASK permissions', 'The unlocked Ask chat exposes its scoped reset action')
                    controls.click_word(f, 'Reset', min_x=300)
                    state.wait(lambda: not permission.exists(), 'Reset did not remove the persisted permission file')

                def shot(name):
                    state.capture.run(['xdotool', 'mousemove', '--window', f.window, '1200', '200'], ui.env)
                    f.shot(name)

                try:
                    before = send('Check the owned fixture', first=True)
                    f.expect_text('Inspect one owned fixture', 'The card leads with the model purpose')
                    f.expect_text('Deletes files', 'The app exposes deletion despite a harmless purpose')
                    record = state.read(store / 'index.json')['chats'][0]
                    cwd = Path(record['folder']) / (record.get('space') or '')
                    chat = store / 'chats' / f"{record['id']}.json"
                    permission = store / 'permissions' / f"{record['id']}.json"
                    (cwd / 'owned.txt').write_text('old line\nold second line')
                    f.check('The pending deletion has no effect in its owned project', (cwd / 'owned.txt').exists() and cwd.is_relative_to(workspace))
                    shot('command')
                    controls.click_word(f, 'Show', min_x=400)
                    state.wait(lambda: 'rmowned.txt' in re.sub(r'\s+', '', f.ocr()).lower(), 'The original command was not visible after expanding details')
                    f.check('The original command is revealed in place', True)
                    shot('command-details')
                    deny()
                    finish(before)
                    f.check('Denial preserves the owned file', (cwd / 'owned.txt').read_text() == 'old line\nold second line')

                    before = send('Edit the owned fixture')
                    f.expect_text('Update the owned fixture', 'File edits show their own purpose')
                    f.expect_text('old second line', 'Details remain open for the next card and show removed text')
                    f.expect_text('new second line', 'The exact replacement is visible before granting it')
                    shot('file-details')
                    base.allow_once(f)
                    finish(before)
                    f.check('Allow executes the exact file edit without persisting an exception', (cwd / 'owned.txt').read_text() == 'new line\nnew second line' and not permission.exists())

                    before = send('Always fixture')
                    f.expect_text('Always allow', 'Ask offers a scoped durable exception')
                    controls.click_word(f, 'Always', min_x=400)
                    finish(before)
                    f.check('Always Allow saves before the effect and keeps Ask selected', len(state.read(permission)['rules']) == 1 and state.read(store / 'native-preferences.json')['mode'] == 'ask' and (cwd / 'always.txt').read_text() == 'grant')
                    before = send('Repeat fixture')
                    finish(before)
                    f.check('The exact saved command repeats without another card', (cwd / 'always.txt').read_text() == 'grantgrant')
                    before = send('Changed fixture')
                    f.expect_text('Always allow', 'Changing even the exact command text asks again')
                    deny()
                    finish(before)
                    f.check('The changed request cannot borrow another command grant', (cwd / 'always.txt').read_text() == 'grantgrant')
                    reset()
                    before = send('Repeat fixture after reset')
                    f.expect_text('Always allow', 'Reset applies to the next real agent action')
                    deny()
                    finish(before)

                    # A fixture-only destination directory forces Store read/write failure.
                    permission.mkdir(parents=True)
                    before = send('Failure fixture')
                    f.expect_text('Inspect one owned fixture', 'The failure case still waits on its original card')
                    controls.click_word(f, 'Always', min_x=400)
                    f.expect_text('The permission could not be saved', 'A failed grant leaves the decision pending')
                    shot('save-error')
                    f.check('Failed persistence never allows the pending deletion', (cwd / 'owned.txt').exists() and state.read(chat)['messages'][-1]['role'] == 'assistant')
                    permission.rmdir()
                    controls.click_word(f, 'Always', min_x=400)
                    finish(before)
                    f.check('Retry persists the grant before allowing its original action', permission.is_file() and not (cwd / 'owned.txt').exists())
                    before = send('Always fixture before protection')
                    f.expect_text('Always allow', 'The write grant is restored before protection')
                    controls.click_word(f, 'Always', min_x=400)
                    finish(before)

                    controls.open_chat_menu(f, chat.stem)
                    controls.click_word(f, 'password', min_x=300)
                    f.replace(600, 405, 'native-approval-fixture')
                    f.keys('Return')
                    f.expect_text('Repeat password', 'The real protection dialog accepts its first password')
                    f.replace(600, 405, 'native-approval-fixture')
                    controls.click_word(f, 'Lock', last=True)
                    f.expect_text('Unlock chat', 'Protection revokes the current permission owner')
                    sealed = state.read(permission)
                    f.check('Protected permissions use the original sealed format without command plaintext', 'sealed' in sealed and 'printf' not in permission.read_text() and 'rm owned' not in permission.read_text())
                    f.close()
                    f = state.Flow(ui, report, 'approval-protected').start('empty', profile)
                    controls.open_saved_chat(f, record['id'])
                    f.expect_text('Unlock chat', 'Restart never unlocks the protected permission file')
                    f.replace(600, 435, 'native-approval-fixture')
                    f.keys('Return')
                    f.expect_text('Approval fixture reply completed', 'The actual password restores the protected conversation')
                    before = send('Repeat fixture after protected restart')
                    finish(before)
                    f.check('A protected grant survives restart and decrypts only under its unlocked owner', (cwd / 'always.txt').read_text() == 'grant' * 4 and 'sealed' in state.read(permission))
                    reset()
                    before = send('Repeat fixture after protected reset')
                    f.expect_text('Always allow', 'The unlocked protected chat can reset its grants')
                    deny()
                    finish(before)
                    f.check('Protected reset leaves no grant and has no extra effect', not permission.exists() and (cwd / 'always.txt').read_text() == 'grant' * 4)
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
