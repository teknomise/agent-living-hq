# REAL opencode, no model call: start `opencode serve` as a session leader, run a shell command through its
# own API, look where the process lives, kill the runtime, look again.
import base64, json, os, re, signal, subprocess, sys, threading, time, urllib.request, urllib.error
os.environ["HOME"] = "/work/home"
os.makedirs("/work/ws/probe-ws", exist_ok=True)
PORT = 19444
p = subprocess.Popen(["/bin2/opencode", "serve", "--hostname", "127.0.0.1", "--port", str(PORT)], cwd="/work/ws/probe-ws",
                     stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
pw = None
t0 = time.time()
while time.time() - t0 < 60 and not pw:
    m = re.search(rb"server password (\S+)", p.stdout.readline())
    pw = m and m.group(1).decode()
threading.Thread(target=lambda: [None for _ in p.stdout], daemon=True).start()
auth = "Basic " + base64.b64encode(("opencode:" + pw).encode()).decode()
def call(m, path, body=None):
    r = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", method=m, data=None if body is None else json.dumps(body).encode(),
                               headers={"Authorization": auth, "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(r, timeout=15) as f: return f.status, f.read()[:600].decode()
    except urllib.error.HTTPError as e: return e.code, e.read()[:600].decode()
    except Exception as e: return 0, repr(e)
def ps(tag):
    print("--", tag); print(subprocess.run(["ps", "-eo", "pid,ppid,sid,pgid,stat,args"], capture_output=True, text=True).stdout and "\n".join(
        l[:150] for l in subprocess.run(["ps", "-eo", "pid,ppid,sid,pgid,stat,args"], capture_output=True, text=True).stdout.splitlines() if re.search(r"PID|sleep 27[78]|19444", l) and "probe.py" not in l))
for _ in range(60):
    if call("GET", "/api/info")[0] == 200: break
    time.sleep(0.5)
s, b = call("POST", "/api/session", {"location": {"directory": "/work/ws/probe-ws"}, "title": "probe"})
sid = json.loads(b)["data"]["id"]
for cmd in ("sleep 277", "sleep 278 & echo started"):
    res = {}
    t = threading.Thread(target=lambda: res.update(r=call("POST", f"/api/session/{sid}/shell", {"command": cmd})), daemon=True)
    t.start(); t.join(6); print("shell", repr(cmd), "->", res.get("r", "still running"))
time.sleep(1)
ps(f"runtime alive (pid {p.pid})")
os.kill(p.pid, signal.SIGKILL); p.wait(); time.sleep(2)
ps("2 s after the runtime was killed")
subprocess.run(["pkill", "-f", "^sleep 27[78]$"])
