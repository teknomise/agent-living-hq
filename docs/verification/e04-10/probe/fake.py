# Deterministic OpenAI-compatible provider: the model name picks the failure. No network, no quota.
import json, time, sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
HITS = {}
E = {
 'r429ra': (429, {'retry-after': '3600'}, {'error': {'message': 'Rate limit reached', 'type': 'rate_limit_error'}}),
 'r429short': (429, {'retry-after': '1'}, {'error': {'message': 'Rate limit reached', 'type': 'rate_limit_error'}}),
 'r429': (429, {}, {'error': {'message': 'Rate limit reached', 'type': 'rate_limit_error'}}),
 'quota': (429, {}, {'error': {'message': 'You exceeded your current quota', 'type': 'insufficient_quota', 'code': 'insufficient_quota'}}),
 'free': (429, {'retry-after': '7200'}, {'type': 'error', 'error': {'type': 'FreeUsageLimitError', 'message': 'Free usage exceeded'}}),
 'pay': (402, {}, {'error': {'message': 'Payment required', 'type': 'billing_error'}}),
 'auth': (401, {}, {'error': {'message': 'Invalid API key', 'type': 'authentication_error'}}),
 'down': (503, {}, {'error': {'message': 'Service unavailable', 'type': 'server_error'}}),
}
class H(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers['content-length'])) or b'{}')
        m = body.get('model', '')
        HITS[m] = HITS.get(m, 0) + 1
        print('HIT', m, HITS[m], round(time.time(), 1), flush=True)
        if m in E:
            code, headers, payload = E[m]
            data = json.dumps(payload).encode()
            self.send_response(code)
            for k, v in headers.items(): self.send_header(k, v)
            self.send_header('content-type', 'application/json'); self.send_header('content-length', str(len(data))); self.end_headers()
            return self.wfile.write(data)
        chunks = [{'choices': [{'index': 0, 'delta': {'role': 'assistant', 'content': 'DONE'}}]},
                  {'choices': [{'index': 0, 'delta': {}, 'finish_reason': 'stop'}], 'usage': {'prompt_tokens': 11, 'completion_tokens': 3, 'total_tokens': 14}}]
        data = ''.join('data: ' + json.dumps(dict(c, id='x', object='chat.completion.chunk', model=m, created=0)) + '\n\n' for c in chunks).encode() + b'data: [DONE]\n\n'
        self.send_response(200); self.send_header('content-type', 'text/event-stream'); self.send_header('content-length', str(len(data))); self.end_headers()
        self.wfile.write(data)
ThreadingHTTPServer(('127.0.0.1', 9911), H).serve_forever()
