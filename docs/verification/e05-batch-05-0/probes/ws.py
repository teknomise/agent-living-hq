# Minimal WebSocket client and API helper for the probe (standard library only).
import base64, json, os, socket, struct, sys, time, urllib.request, urllib.error
AUTH = 'Basic ' + base64.b64encode(b'opencode:' + sys.argv[1].encode()).decode()
PORT = 4096
LOC = '?location[directory]=/work/ws'
def call(method, path, body=None, extra=None, auth=True):
    h = {'content-type': 'application/json', **(extra or {})}
    if auth:
        h['authorization'] = AUTH
    req = urllib.request.Request(f'http://127.0.0.1:{PORT}{path}', method=method, data=None if body is None else json.dumps(body).encode(), headers=h)
    try:
        with urllib.request.urlopen(req, timeout=90) as r:
            t = r.read().decode()
            return r.status, json.loads(t) if t else None
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode()[:300]
class WS:
    def __init__(self, path):
        self.s = socket.create_connection(('127.0.0.1', PORT), timeout=10)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall(f'GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n'.encode())
        buf = b''
        while b'\r\n\r\n' not in buf:
            d = self.s.recv(4096)
            if not d:
                break
            buf += d
        head, _, self.buf = buf.partition(b'\r\n\r\n')
        self.status = head.split(b'\r\n')[0].decode()
        self.closed = None
        self.kinds = {}
    def send(self, data, op=1):
        data = data.encode() if isinstance(data, str) else data
        mask = os.urandom(4)
        n = len(data)
        head = bytes([0x80 | op]) + (bytes([0x80 | n]) if n < 126 else bytes([0x80 | 126]) + struct.pack('>H', n))
        self.s.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))
    def read(self, seconds=2):
        end = time.time() + seconds
        out = b''
        controls = []
        while time.time() < end and self.closed is None:
            self.s.settimeout(max(0.05, end - time.time()))
            try:
                d = self.s.recv(65536)
                if not d:
                    self.closed = 'eof'
                self.buf += d
            except socket.timeout:
                pass
            while len(self.buf) >= 2:
                op, n, at = self.buf[0] & 15, self.buf[1] & 127, 2
                if n == 126:
                    n, at = struct.unpack('>H', self.buf[2:4])[0], 4
                elif n == 127:
                    n, at = struct.unpack('>Q', self.buf[2:10])[0], 10
                if len(self.buf) < at + n:
                    break
                body, self.buf = self.buf[at:at + n], self.buf[at + n:]
                self.kinds[op] = self.kinds.get(op, 0) + 1
                if op == 8:
                    self.closed = (struct.unpack('>H', body[:2])[0] if len(body) >= 2 else None, body[2:].decode(errors='replace'))
                elif op == 9:
                    self.send(body, 10)
                elif body[:1] in (b'\x00', b'{') and op in (1, 2):
                    controls.append(body[:200])
                    if body[:1] == b'{':
                        out += body
                else:
                    out += body
        return out.decode(errors='replace'), controls
    def close(self):
        try:
            self.send(struct.pack('>H', 1000), 8)
            self.s.close()
        except OSError:
            pass
