IMG=rust:1.100.1-bookworm@sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85
B=$(cd $SP/target; find . -name 'executor_identity-*' -type f -perm -u+x | head -1)
go() { docker run --init --rm --name ei$1 --label agent-hq.task=AHQ-E04-02 --network none --user 1000:1000 --cpus $2 --memory 3g --memory-swap 3g --pids-limit 1024 --cap-drop ALL --security-opt no-new-privileges -v $SP/target:/target:ro -v $SP/work_ei/backend:/work:ro -w /work $IMG bash -c '
end=$((SECONDS+60)); one() { n=0;bad=0;slow=0; while [ $SECONDS -lt $end ]; do n=$((n+1)); a=$(date +%s%N); /target/'$B' > /tmp/o$1 2>&1 || { bad=$((bad+1)); grep -A1 panicked /tmp/o$1; }; b=$(( ($(date +%s%N)-a)/1000000 )); [ $b -gt 2500 ] && { slow=$((slow+1)); echo slow $b; }; done; echo "runs=$n bad=$bad slow=$slow"; }
for i in $(seq '$3'); do one $i & done; wait'; }
go 1 4 4 & go 2 1 3 & wait
