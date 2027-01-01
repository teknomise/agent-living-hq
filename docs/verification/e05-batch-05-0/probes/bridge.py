# Inside the container: one agent TUI on a PTY, attached to an existing session. Bytes go out as base64
# lines; input and resize come in as JSON lines. No network port.
import sys, os, pty, json, base64, fcntl, termios, struct, signal, select
pw, sid = sys.argv[1], sys.argv[2]
pid, fd = pty.fork()
if pid == 0:
    os.chdir('/work/ws')
    os.execve('/bin2/opencode', ['opencode', 'mini', '--server', 'http://127.0.0.1:4096', '--session', sid],
              {'HOME': '/work/home', 'PATH': '/usr/local/bin:/usr/bin:/bin', 'TERM': 'xterm-256color', 'OPENCODE_PASSWORD': pw})
buf = b''
while True:
    ready = select.select([fd, 0], [], [], 1)[0]
    if fd in ready:
        try:
            d = os.read(fd, 65536)
        except OSError:
            break
        if not d:
            break
        os.write(1, base64.b64encode(d) + b'\n')
    if 0 in ready:
        d = os.read(0, 65536)
        if not d:
            break
        buf += d
        while b'\n' in buf:
            line, buf = buf.split(b'\n', 1)
            m = json.loads(line)
            if 'data' in m:
                os.write(fd, m['data'].encode())
            else:
                fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack('HHHH', m['rows'], m['cols'], 0, 0))
                os.kill(pid, signal.SIGWINCH)
os.kill(pid, signal.SIGKILL)
