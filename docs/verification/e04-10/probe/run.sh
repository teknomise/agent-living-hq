export HOME=/tmp/h; mkdir -p $HOME/.config/opencode /tmp/w; cd /tmp/w
python3 - <<'P'
import json
models = {m: {'limit': {'context': 100000, 'output': 4000}} for m in 'ok r429ra r429short r429 quota free pay auth down'.split()}
json.dump({'model': 'fake/ok', 'providers': {'fake': {'name': 'Fake', 'package': '@opencode/ai/providers/openai-compatible', 'settings': {'baseURL': 'http://127.0.0.1:9911/v1', 'apiKey': 'synthetic'}, 'models': models}}}, open('/tmp/h/.config/opencode/opencode.json', 'w'))
P
python3 /probe/fake.py > /tmp/fake.log 2>&1 &
/oc/opencode serve --port 4096 --hostname 127.0.0.1 > /tmp/serve.log 2>&1 &
for i in $(seq 100); do (exec 3<>/dev/tcp/127.0.0.1/4096) 2>/dev/null && break; sleep 0.3; done; sleep 3
python3 /probe/client.py "$(sed -n 's/^server password //p' /tmp/serve.log)"
echo '== provider hits'; awk '{print $2}' /tmp/fake.log | sort | uniq -c
