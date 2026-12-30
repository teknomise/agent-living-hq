#!/bin/bash
# usage: run.sh fixture|real
D=$(dirname $(readlink -f $0))
IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
net=none; [ "$1" = real ] && net=bridge
uptime
timeout 3000 docker run --rm --init --name ahq-g22-$1 --label agent-hq.task=AHQ-E04-CL --network $net --user 1000:1000 --cpus 4 --memory 6g --memory-swap 6g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges \
  --tmpfs /work:uid=1000,gid=1000,mode=755,exec -v $D/bin:/bin2:ro -v $D/../g22.py:/g22.py:ro -e MODE=$1 -e SMALL=${SMALL:-0} $IMG python3 -I /g22.py
uptime
