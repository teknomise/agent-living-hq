#!/bin/bash
# lane.sh <lane-no> mutation... : one private copy of the target dir per lane
L=$1; shift; T=$SP/target_l$L; [ -d $T ] || cp -a $SP/target2 $T
for m in "$@"; do
  NAME=ahq-r2b-l$L TARGET=$T CPUS=5 MUTATE="python3 -I $SP/mut.py $m" ARGS="${ARGS:-}" $SP/suite.sh ${MT:-"--lib" "--bins" "--test integrity" "--test executor_identity" "--test cancel_safety" "--test sessions"} > $SP/logs/mutation-$m.log 2>&1
done
