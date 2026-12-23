#!/bin/bash
# mutate.sh <name>... : one mutation after the other, in a copy, with the tests that guard it
for m in "$@"; do
  T=("--lib" "--test hardening")
  case $m in n22*|n23*|n11*|n10*) T+=("--test sessions");; esac
  NAME=ahq-r2c-mut TARGET=$SP/target ARGS="${ARGS:-}" MUTATE="python3 -I $SP/mut.py $m" $SP/suite.sh "${T[@]}" > $SP/logs/mutation-$m.log 2>&1
done
