#!/bin/bash
D=$(dirname $(readlink -f $0)); R=/usr/local/share/ai-projects/agent-living-hq
IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
C=ahq-g22-web
docker run -d --rm --init --name $C --label agent-hq.task=AHQ-E04-CL --user 1000:1000 --cpus 4 --memory 6g --memory-swap 6g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges -p 127.0.0.1:18319:18081 --tmpfs /work:uid=1000,gid=1000,mode=755,exec -v $D/../bin:/bin2:ro -v $D/stack.sh:/stack.sh:ro $IMG bash /stack.sh > /dev/null
(cd $R && AHQ_CP_URL=http://127.0.0.1:18319 exec node node_modules/vite/bin/vite.js preview --outDir $R/dist --host 127.0.0.1 --port 3919 --strictPort > $D/vite.log 2>&1) & V=$!
for i in $(seq 60); do curl -sf -o /dev/null http://127.0.0.1:3919/api/healthz && break; sleep 1; done
uptime; (cd $D && timeout 1500 node browser.cjs); uptime
kill $V; docker stop -t 3 $C > /dev/null
