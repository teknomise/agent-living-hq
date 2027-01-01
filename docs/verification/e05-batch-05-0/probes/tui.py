# Option B: the agent TUI attached to the existing server and session. What it shows, where its input
# goes, what it starts, and what it can do past Agent HQ's rules.
import sys, json, time, os, pty, fcntl, termios, struct, signal, select, re, subprocess
exec(open('/work/ws.py').read())
PW = sys.argv[1]
RULES = [{'action': 'edit', 'resource': '*', 'effect': 'ask'}, {'action': 'shell', 'resource': '*', 'effect': 'ask'}]
sid = call('POST', '/api/session', {'location': {'directory': '/work/ws'}, 'title': 'tui-probe', 'permissions': RULES})[1]['data']['id']
def messages():
    return json.dumps(call('GET', f'/api/session/{sid}/message')[1])
def sessions():
    return len(call('GET', '/api/session' + LOC)[1]['data'])
def procs():
    out = subprocess.run(['ps', '-eo', 'rss,cmd'], capture_output=True, text=True).stdout
    return [l.strip()[:90] for l in out.splitlines() if '/bin2/opencode' in l and 'ps -eo' not in l]
def wait(fn, s=90):
    end = time.time() + s
    while time.time() < end:
        if fn():
            return True
        time.sleep(1)
    return False
print('prompt', call('POST', f'/api/session/{sid}/prompt', {'text': 'Do not use any tool. Reply with the single word HALO-API.'})[0])
answered = wait(lambda: re.search(r'"type": ?"text", ?"text": ?"[^"]*HALO-API', messages()) is not None)
print('model answered', answered, '| limit seen', 'free-limit' in messages() or 'limit' in messages().lower()[-1500:])
before = sessions()
print('sessions before attach', before, '| processes', procs())
SEEN = bytearray()
def start():
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir('/work/ws')
        os.execve('/bin2/opencode', ['opencode', 'mini', '--server', 'http://127.0.0.1:4096', '--session', sid],
                  {'HOME': '/work/home', 'PATH': '/usr/local/bin:/usr/bin:/bin', 'TERM': 'xterm-256color', 'OPENCODE_PASSWORD': PW, 'OPENCODE_SERVER_PASSWORD': PW})
    size(fd, 30, 100)
    return pid, fd
def size(fd, rows, cols):
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', rows, cols, 0, 0))
def read(fd, s):
    end, out = time.time() + s, bytearray()
    while time.time() < end:
        if select.select([fd], [], [], 0.3)[0]:
            try:
                d = os.read(fd, 65536)
            except OSError:
                break
            if not d:
                break
            out += d
            # answer the terminal queries a real terminal would answer
            if b'\x1b[6n' in d: os.write(fd, b'\x1b[1;1R')
            if b'\x1b[c' in d: os.write(fd, b'\x1b[?1;2c')
    SEEN.extend(out)
    return re.sub(r'\x1b\[[0-9;?<>=$ ]*[a-zA-Z~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)|\x1b[P_^][^\x1b]*\x1b\\|\x1b.', '', out.decode(errors='replace'))
def type_line(fd, text):
    os.write(fd, text.encode()); read(fd, 1.5); os.write(fd, b'\r')
pid, fd = start()
shown = read(fd, 12)
print('attached: history shown', 'HALO-API' in shown, '| bytes', len(SEEN), '| screen tail', repr(shown[-300:]))
print('processes with one TUI', procs(), '| sessions', sessions())
type_line(fd, 'Do not use any tool. Reply with the single word DARI-TUI.')
got = wait(lambda: 'DARI-TUI' in messages(), 30); read(fd, 15)
print('input reaches the same session', got, '| new sessions', sessions() - before)
size(fd, 40, 140); os.kill(pid, signal.SIGWINCH); after = read(fd, 4)
print('resize redraws', len(after) > 0, len(after))
os.kill(pid, signal.SIGKILL); os.waitpid(pid, 0)
pid, fd = start(); again = read(fd, 12)
print('reconnect (new client) shows history', 'HALO-API' in again, 'DARI-TUI' in again)
type_line(fd, '!touch /work/ws/tui-bang')
made = wait(lambda: os.path.exists('/work/ws/tui-bang'), 15); read(fd, 3)
pending = call('GET', f'/api/session/{sid}/permission')[1]['data']
print('"!" shell from the TUI ran', made, '| permission asked', len(pending), '| recorded in the session', 'tui-bang' in messages())
type_line(fd, '/')
menu = read(fd, 4)
print('slash menu offers', sorted(set(re.findall(r'/[a-z-]{2,20}', menu)))[:40])
print('synthetic password in all terminal bytes:', PW.encode() in SEEN)
os.kill(pid, signal.SIGKILL); os.waitpid(pid, 0)
print('SID', sid)
