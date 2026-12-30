#!/bin/bash
# inside the disposable container: SurrealDB + Control Plane + Executor + REAL opencode, empty HOME
set -u
export HOME=/work/home
mkdir -p /work/home /work/state/spool /work/ipc /work/ws/e07-ws /work/ws/e07-other
cd /work
/bin2/surreal start --user root --pass r4-synthetic --bind 127.0.0.1:18002 surrealkv:///work/state/db > /work/state/surreal.log 2>&1 &
for i in $(seq 100); do (exec 3<>/dev/tcp/127.0.0.1/18002) 2>/dev/null && break; sleep 0.2; done; sleep 2
export POC01_SOCKET_DIR=/work/ipc POC01_CP_IDENTITY_FILE=/work/state/cp.identity
cat > /work/cp.sh <<'X'
#!/bin/bash
export HOME=/work/home POC01_SOCKET_DIR=/work/ipc POC01_CP_IDENTITY_FILE=/work/state/cp.identity; cd /work
export AHQ_EXECUTOR_HEARTBEAT_MS=1000 AHQ_EXECUTOR_HEARTBEAT_TIMEOUT_MS=1000 AHQ_EXECUTOR_QUERY_TIMEOUT_MS=3000
POC01_HTTP_PORT=18080 AHQ_SURREAL_URL=ws://127.0.0.1:18002 AHQ_SURREAL_NS=r4 AHQ_SURREAL_DB=r4 AHQ_SURREAL_USER=root AHQ_SURREAL_PASS=r4-synthetic \
  AHQ_WORKSPACE_ROOT=/work/ws AHQ_INITIAL_OWNER_PASSWORD=r4-synthetic-owner-pass AHQ_INITIAL_OWNER_PRINCIPAL=owner /bin2/agent-hq-server >> /work/state/server.log 2>&1
X
bash /work/cp.sh &
for i in $(seq 100); do [ -s /work/state/cp.identity ] && break; sleep 0.2; done; sleep 1
cat > /work/ex.sh <<'X'
#!/bin/bash
export HOME=/work/home POC01_SOCKET_DIR=/work/ipc POC01_CP_IDENTITY_FILE=/work/state/cp.identity; cd /work
POC01_LEDGER_PATH=/work/state/ledger.jsonl POC01_EXTERNAL_EPOCH_PATH=/work/state/epoch.txt POC01_FIXTURE_BIN=/bin2/poc-fixture POC01_SPAWN_COUNT_FILE=/work/state/spawn-count.txt \
  POC01_ALLOW_UNVERIFIED_CGROUP=1 POC07_SPOOL_DIR=/work/state/spool AHQ_OPENCODE_BIN=/bin2/fake-oc-server.py FAKE_OC_VERSION=2.5.1 POC03_WORKSPACE_ROOT=/work/ws /bin2/agent-hq-executor >> /work/state/executor.log 2>&1
X
bash /work/ex.sh &
# loopback-only Control Plane -> container address
python3 -c '
import socket, threading
l = socket.socket(); l.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); l.bind(("0.0.0.0", 18081)); l.listen(64)
def pipe(a, b):
    try:
        while True:
            d = a.recv(65536)
            if not d: break
            b.sendall(d)
    except OSError: pass
    for s in (a, b):
        try: s.shutdown(socket.SHUT_RDWR)
        except OSError: pass
while True:
    c, _ = l.accept()
    try: s = socket.create_connection(("127.0.0.1", 18080))
    except OSError: c.close(); continue
    threading.Thread(target=pipe, args=(c, s), daemon=True).start(); threading.Thread(target=pipe, args=(s, c), daemon=True).start()
' &
echo STACK_STARTED
wait
