IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
C=ahq-e11-smoke; R=/usr/local/share/ai-projects/agent-living-hq
cd $SP/smoke
docker run -d --rm --init --name $C --label agent-hq.task=AHQ-E04-11 --user 1000:1000 --cpus 4 --memory 6g --memory-swap 6g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges -p 127.0.0.1:18319:18081 --tmpfs /work:uid=1000,gid=1000,mode=755,exec -v $PWD/bin:/bin2:ro -v $PWD/stack.sh:/stack.sh:ro $IMG bash /stack.sh
(cd $R && AHQ_CP_URL=http://127.0.0.1:18319 exec node node_modules/vite/bin/vite.js preview --outDir $R/dist --host 127.0.0.1 --port 3919 --strictPort > $SP/smoke/vite.log 2>&1) & V=$!
ok=; for i in $(seq 40); do curl -sf -o /dev/null http://127.0.0.1:3919/api/healthz && { ok=1; break; }; sleep 1; done
if [ -n "$ok" ]; then timeout 500 node $SP/smoke/smoke.cjs | tee $SP/smoke/walkthrough.txt; else docker logs $C 2>&1 | tail; fi
docker exec $C sh -c "cat /work/state/server.log" > $SP/smoke/server.log 2>&1; docker exec $C sh -c "cat /work/state/executor.log" > $SP/smoke/executor.log 2>&1
kill $V; docker stop -t 3 $C
