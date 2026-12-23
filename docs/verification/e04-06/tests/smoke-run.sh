cd $SP/smoke; cp $SP/target/debug/{agent-hq-server,agent-hq-executor,poc-fixture} bin/
IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
docker run -d --rm --init --name ahq-e06-smoke --label agent-hq.task=AHQ-E04-06 --user 1000:1000 --cpus 4 --memory 6g --memory-swap 6g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges -p 127.0.0.1:18317:18081 --tmpfs /work:uid=1000,gid=1000,mode=755,exec -v $PWD/bin:/bin2:ro -v $PWD/stack.sh:/stack.sh:ro $IMG bash /stack.sh
cd /usr/local/share/ai-projects/agent-living-hq
AHQ_CP_URL=http://127.0.0.1:18317 node node_modules/vite/bin/vite.js preview --outDir $SP/fe-dist --host 127.0.0.1 --port 3917 --strictPort > $SP/smoke/vite.log 2>&1 & V=$!
ok=; for i in $(seq 40); do curl -sf -o /dev/null http://127.0.0.1:3917/api/healthz && { ok=1; break; }; sleep 1; done
if [ -n "$ok" ]; then timeout 500 node $SP/smoke/smoke-e06.cjs | tee $SP/smoke/smoke.log; else docker logs ahq-e06-smoke 2>&1 | tail; docker exec ahq-e06-smoke sh -c 'which python3; ps aux | tail; cat /work/state/*.log | tail -20'; fi
kill $V; docker stop -t 3 ahq-e06-smoke
