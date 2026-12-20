#!/usr/bin/env python3
"""Runs the installed Claude Code in a terminal of its own against a listening Lenz, with a model that plays a part.

Started by `the_installed_claude_code_speaks_with_lenz` (crates/agent/src/companion/tests.rs), which is the Lenz and checks
what comes out; the variables that name it are in the environment. Everything stays in the folder given: a made-up
home and settings folder (`claude/`), an invented project (`shop/`) and a fake model on loopback. No sign-in, no real
model, nothing of the user's is read or written. Linux and macOS.

Writes `report.json` there: `model`, all that the model was sent; `screen`, the text Claude Code drew.
"""
import fcntl
import http.server
import json
import os
import pty
import re
import select
import shutil
import signal
import struct
import sys
import termios
import threading
import time

ROOT = sys.argv[1]
CONF, PROJECT = os.path.join(ROOT, 'claude'), os.path.join(ROOT, 'shop')
FILE = os.path.join(PROJECT, 'cart.txt')
KEY = 'sk-ant-fake-' + '0' * 40
sent, done, waits = [], threading.Event(), threading.Event()


def use(number, name, given):
    return {'type': 'tool_use', 'id': f'toolu_{number}', 'name': name, 'input': given}


PART = [use(1, 'Read', {'file_path': FILE}),
        use(2, 'Edit', {'file_path': FILE, 'old_string': 'l.price for', 'new_string': 'l.price * l.qty for', 'replace_all': False}),
        use(3, 'mcp__plugin_lenz_lenz__show', {'id': 'total', 'canvas': {'title': 'How total works', 'nodes': []}})]


class Model(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def log_message(self, *_):
        pass

    def reply(self, body, kind='application/json'):
        self.send_response(200)
        self.send_header('content-type', kind)
        self.send_header('content-length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_HEAD(self):
        self.reply(b'')

    def do_GET(self):
        self.reply(b'{"data": [], "has_more": false}')

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get('content-length', 0))) or b'{}')
        if 'count_tokens' in self.path or '/messages' not in self.path:
            return self.reply(b'{"input_tokens": 10}')
        block = {'type': 'text', 'text': 'Done.'}
        if any(t.get('name') == 'Edit' for t in body.get('tools', [])):
            text = json.dumps(body['messages'], ensure_ascii=False)
            sent.append(text)
            sent.extend(t['description'] for t in body['tools'] if t['name'] == PART[2]['name'])
            parts = [p for m in body['messages'] if isinstance(m['content'], list) for p in m['content']]
            used = sum(p.get('type') == 'tool_use' for p in parts)
            if 'wait for me' in text:
                waits.set()
                time.sleep(5)
            elif 'change it' in text and used < len(PART):
                block = PART[used]
            elif used:
                done.set()
        tool = block['type'] == 'tool_use'
        start = {**block, 'input': {}} if tool else {'type': 'text', 'text': ''}
        delta = {'type': 'input_json_delta', 'partial_json': json.dumps(block['input'])} if tool else {'type': 'text_delta', 'text': block['text']}
        message = {'id': f'msg_{time.time()}', 'type': 'message', 'role': 'assistant', 'model': body.get('model'), 'content': [], 'stop_reason': None,
                   'stop_sequence': None, 'usage': {'input_tokens': 10, 'output_tokens': 1}}
        events = [('message_start', {'message': message}), ('content_block_start', {'index': 0, 'content_block': start}),
                  ('content_block_delta', {'index': 0, 'delta': delta}), ('content_block_stop', {'index': 0}),
                  ('message_delta', {'delta': {'stop_reason': 'tool_use' if tool else 'end_turn', 'stop_sequence': None}, 'usage': {'output_tokens': 5}}),
                  ('message_stop', {})]
        try:
            self.reply(''.join(f'event: {name}\ndata: {json.dumps({"type": name, **data})}\n\n' for name, data in events).encode(), 'text/event-stream')
        except BrokenPipeError:
            pass  # Escape ended the request.


def main():
    home = os.path.join(ROOT, 'home')
    os.makedirs(home, exist_ok=True)
    settings = {'hasCompletedOnboarding': True, 'theme': 'dark', 'customApiKeyResponses': {'approved': [KEY[-20:]], 'rejected': []},
                'projects': {PROJECT: {'hasTrustDialogAccepted': True, 'hasCompletedProjectOnboarding': True}}}
    for folder in (home, CONF):
        with open(os.path.join(folder, '.claude.json'), 'w') as f:
            json.dump(settings, f)
    model = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Model)
    threading.Thread(target=model.serve_forever, daemon=True).start()
    claude = shutil.which('claude')
    env = {**os.environ, 'HOME': home, 'CLAUDE_CONFIG_DIR': CONF, 'TERM': 'xterm-256color', 'LANG': 'C.UTF-8', 'ANTHROPIC_API_KEY': KEY,
           'ANTHROPIC_BASE_URL': f'http://127.0.0.1:{model.server_port}', 'CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC': '1', 'DISABLE_AUTOUPDATER': '1'}
    pid, terminal = pty.fork()
    if pid == 0:
        os.chdir(PROJECT)
        os.execve(claude, [claude, '--permission-mode', 'manual'], env)
    fcntl.ioctl(terminal, termios.TIOCSWINSZ, struct.pack('HHHH', 40, 120, 0, 0))
    screen = bytearray()

    def pump(seconds, until=lambda: False):
        end = time.time() + seconds
        while time.time() < end and not until():
            if select.select([terminal], [], [], .1)[0]:
                try:
                    screen.extend(os.read(terminal, 65536))
                except OSError:
                    return

    def typed(text):
        os.write(terminal, text.encode())

    try:
        pump(15, lambda: b'cart.txt#L1-2' in screen)
        typed(' change it')
        pump(.7)
        typed('\r')
        pump(15, lambda: b'Do you want' in screen)
        pump(1)
        typed('\r')
        pump(15, done.is_set)
        pump(1)
        done.clear()
        typed('/lenz:lenz-sketch total')
        pump(.7)
        typed('\r')
        pump(15, done.is_set)
        pump(1)
        typed('wait for me')
        pump(.7)
        typed('\r')
        pump(10, waits.is_set)
        pump(.5)
        typed('\x1b')
        pump(2)
        typed('\x15')  # Escape put the prompt back into the line.
        pump(.5)
        typed('/exit\r')
        pump(3)
    finally:
        for stop in (signal.SIGINT, signal.SIGTERM, signal.SIGKILL):
            try:
                os.kill(pid, stop)
            except ProcessLookupError:
                break
            time.sleep(.5)
            if os.waitpid(pid, os.WNOHANG)[0]:
                break
    text = re.sub(rb'\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[\[\(][0-9;?<>=]*[A-Za-z]|\x1b.', b' ', bytes(screen)).decode(errors='replace')
    with open(os.path.join(ROOT, 'report.json'), 'w') as f:
        json.dump({'model': '\n'.join(sent), 'screen': ' '.join(text.split())[-6000:]}, f)


if __name__ == '__main__':
    main()
