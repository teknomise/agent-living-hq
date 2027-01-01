# Runs inside the disposable container. Prints COUNTS only, never a value.
cd /work || exit 1
synth='SYNTH-BANNER-PROBE-91c2'
run() { # label, port, command...
  label=$1; port=$2; shift 2
  out=/work/banner-$port.txt
  timeout 7 "$@" >"$out" 2>&1 </dev/null
  printf '%s | lines "server password": %s | lines with the supplied synthetic value: %s | bytes: %s\n' \
    "$label" "$(grep -ci 'server password' "$out")" "$(grep -c "$synth" "$out")" "$(wc -c <"$out")"
  rm -f "$out"
}
bin=/bin2/opencode
run 'pipe, no password given'      4101 env -u OPENCODE_PASSWORD $bin serve --hostname 127.0.0.1 --port 4101
run 'pipe, password given by env'  4102 env OPENCODE_PASSWORD=$synth $bin serve --hostname 127.0.0.1 --port 4102
run 'pipe, password by OPENCODE_SERVER_PASSWORD' 4105 env -u OPENCODE_PASSWORD OPENCODE_SERVER_PASSWORD=$synth $bin serve --hostname 127.0.0.1 --port 4105
if command -v script >/dev/null; then
run 'tty, no password given'       4103 env -u OPENCODE_PASSWORD script -qfc "$bin serve --hostname 127.0.0.1 --port 4103" /dev/null
run 'tty, password given by env'   4104 env OPENCODE_PASSWORD=$synth script -qfc "$bin serve --hostname 127.0.0.1 --port 4104" /dev/null
else echo 'no script(1) in the container: tty case not run'; fi
printf 'log of the probe server (started with OPENCODE_SERVER_PASSWORD) | lines "server password": %s\n' "$(grep -ci 'server password' /work/serve.log)"
