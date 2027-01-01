# Inside the disposable container: runtime restart, with the server password supplied by environment.
PW=SYNTH-PTY-PROBE-7f3a
cd /work/ws || exit 1
start() { OPENCODE_PASSWORD=$PW /bin2/opencode serve --hostname 127.0.0.1 --port 4096 >/work/serve2.log 2>&1 & SERVE=$!; sleep 4; }
code() { python3 -c "
import urllib.request,urllib.error,base64,sys
h={} if sys.argv[1]=='none' else {'authorization':'Basic '+base64.b64encode(b'opencode:'+sys.argv[1].encode()).decode()}
try: print(urllib.request.urlopen(urllib.request.Request('http://127.0.0.1:4096/api/info',headers=h),timeout=20).status)
except urllib.error.HTTPError as e: print(e.code)
" "$1"; }
left() { ps -eo args | grep -cE '^[^ ]*(opencode-pty|bash --norc)'; }
start
echo "no credential: $(code none) | wrong: $(code wrong) | supplied by env: $(code $PW) | banner lines: $(grep -ci 'server password' /work/serve2.log)"
python3 /work/restart.py $PW before
echo "terminal and daemon processes before kill: $(left)"
kill -9 $SERVE; wait $SERVE 2>/dev/null; sleep 3
echo "terminal and daemon processes after kill -9 of the server: $(left)"
start
python3 /work/restart.py $PW after
kill $SERVE; wait $SERVE 2>/dev/null
