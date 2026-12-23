# Part of gen.py, for a harness from before R4 (the source R3 reviewed).
# fake server: a tool process, as a shell tool of a runtime would start it
rep("    if 'HOLD' in prompt:\n", """    if 'TOOL' in prompt:
        import subprocess
        emit(sid, 'session.text.delta', {'delta': 'tool started'})
        loop = 'while true; do date +%s%N >> tool-heartbeat.log; sleep 0.2; done'
        if 'NOHUP' in prompt: loop = "trap '' HUP; " + loop
        p = subprocess.Popen(['bash', '-c', loop], start_new_session=('DETACH' in prompt),
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        open('tool.pid', 'w').write(str(p.pid))
    if 'DAEMON' in prompt:
        # what `some-dev-server &` in a shell tool looks like: the tool shell (own session) ends, the
        # background process stays and is adopted by init
        import subprocess
        subprocess.run(['bash', '-c', "bash -c 'while true; do date +%s%N >> tool-heartbeat.log; sleep 0.2; done' & echo $! > tool.pid"],
            start_new_session=True, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        emit(sid, 'session.text.delta', {'delta': 'background started'})
        time.sleep(2)
    if 'HOLD' in prompt or 'TOOL' in prompt:
""")
# fake CLI: ends normally and leaves a background process behind
rep("""if [[ "$prompt" == *HOLD* ]]; then""", """if [[ "$prompt" == *LEFTOVER* ]]; then
  setsid bash -c 'while true; do date +%s%N >> tool-heartbeat.log; sleep 0.2; done' >/dev/null 2>&1 </dev/null &
  echo $! > "$PWD/tool.pid"
  sleep 0.5
  printf '{"type":"text","sessionID":"%s","part":{"text":"done"}}\\n' "$sess"
  exit 0
fi
if [[ "$prompt" == *HOLD* ]]; then""")
