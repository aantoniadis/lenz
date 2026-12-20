#!/usr/bin/env python3
"""Runs the installed pi with Lenz's extension against a listening Lenz, with a model that plays a part.

Started by `the_installed_pi_speaks_with_lenz` (crates/agent/src/companion/tests.rs), which is the Lenz and checks what comes
out; the variables that name it are in the environment. Everything stays in the folder given: a made-up home and settings
folder, an invented project (`shop/`) and a fake model on loopback, which is the proxy of the environment as well. No
sign-in, no real model, nothing of the user's is read or written. Linux and macOS.

Writes `report.json` there: `model`, all that the model was sent; `asked`, what the extension asked of pi's screen;
`elsewhere`, the requests that came to the proxy and were not for the model.
"""
import http.server
import json
import os
import shutil
import subprocess
import sys
import threading
import time

ROOT, EXTENSION = sys.argv[1:3]
PROJECT, SETTINGS, HOME = (os.path.join(ROOT, name) for name in ('shop', 'settings', 'home'))
FILE = os.path.join(PROJECT, 'cart.txt')
PART = [('read', {'path': 'cart.txt'}),
        ('edit', {'path': 'cart.txt', 'edits': [{'oldText': 'l.price for', 'newText': 'l.price * l.qty for'}]}),
        ('lenz_show', {'id': 'total', 'canvas': {'version': 1, 'shape': 'steps', 'title': 'How total works',
                                                 'nodes': [{'id': 'sum', 'title': 'Add up', 'at': {'file': 'cart.txt', 'lines': [2, 2]}}]}})]
sent, elsewhere, waits = [], [], threading.Event()


class Model(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        elsewhere.append(self.path)
        self.send_error(404)

    do_CONNECT = do_GET

    def do_POST(self):
        if not self.path.endswith('/toy/chat/completions'):
            return self.do_GET()
        body = json.loads(self.rfile.read(int(self.headers['content-length'])))
        text = json.dumps(body['messages'], ensure_ascii=False)
        sent.append(text)
        used = sum(m['role'] == 'tool' for m in body['messages'])
        delta, why = {'role': 'assistant', 'content': 'Done.'}, 'stop'
        if 'wait for me' in text:
            waits.set()
            time.sleep(3)
        elif used < len(PART):
            name, given = PART[used]
            if name in [t['function']['name'] for t in body.get('tools', [])]:
                call = {'index': 0, 'id': f'call_{used}', 'type': 'function', 'function': {'name': name, 'arguments': json.dumps(given)}}
                delta, why = {'role': 'assistant', 'tool_calls': [call]}, 'tool_calls'
        try:
            self.send_response(200)
            self.send_header('content-type', 'text/event-stream')
            self.end_headers()
            for choice in ({'index': 0, 'delta': delta, 'finish_reason': None}, {'index': 0, 'delta': {}, 'finish_reason': why}):
                self.wfile.write(b'data: ' + json.dumps({'id': 'x', 'object': 'chat.completion.chunk', 'model': 'toy-model', 'choices': [choice]}).encode() + b'\n\n')
            self.wfile.write(b'data: [DONE]\n\n')
        except OSError:
            pass  # Escape ended the request.


def main():
    for folder in (SETTINGS, HOME):
        os.mkdir(folder)
    model = http.server.ThreadingHTTPServer(('127.0.0.1', 0), Model)
    threading.Thread(target=model.serve_forever, daemon=True).start()
    here = f'http://127.0.0.1:{model.server_port}'
    with open(os.path.join(SETTINGS, 'models.json'), 'w') as f:
        json.dump({'providers': {'toy': {'baseUrl': f'{here}/toy', 'api': 'openai-completions', 'apiKey': 'none', 'models': [{'id': 'toy-model'}]}}}, f)
    proxy = {name: here for name in ('HTTP_PROXY', 'http_proxy', 'HTTPS_PROXY', 'ALL_PROXY')}
    pi = subprocess.Popen([shutil.which('pi'), '--mode', 'rpc', '--no-session', '--no-mcp', '-e', EXTENSION, '--provider', 'toy', '--model', 'toy-model'],
                          cwd=PROJECT, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding='utf-8',
                          env={**os.environ, **proxy, 'HOME': HOME, 'PI_CODING_AGENT_DIR': SETTINGS, 'PI_OFFLINE': '1', 'LANG': 'C.UTF-8'})
    said = []
    reading = threading.Thread(target=lambda: said.extend(iter(pi.stdout.readline, '')), daemon=True)
    reading.start()

    def until(what, seconds=20):
        end = time.time() + seconds
        while time.time() < end and not what():
            time.sleep(.05)

    def tell(**command):
        pi.stdin.write(json.dumps(command) + '\n')
        pi.stdin.flush()

    def settled():
        return sum('"type":"agent_settled"' in line.replace(' ', '') for line in said)

    try:
        until(lambda: any('(lines 1-2)' in line for line in said))
        tell(type='prompt', message='change it')
        until(lambda: settled() == 1)
        tell(type='prompt', message='/skill:lenz-sketch total')
        until(lambda: settled() == 2)
        tell(type='prompt', message='wait for me')
        until(waits.is_set)
        tell(type='abort')
        until(lambda: settled() == 3)
        pi.stdin.close()
        pi.wait(10)
    finally:
        pi.kill()
    with open(os.path.join(ROOT, 'report.json'), 'w') as f:
        json.dump({'model': '\n'.join(sent), 'asked': ''.join(line for line in said if 'extension_ui_request' in line or '_error' in line), 'elsewhere': elsewhere}, f)


if __name__ == '__main__':
    main()
