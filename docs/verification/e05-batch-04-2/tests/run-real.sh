#!/bin/bash
# usage: SP=<scratch folder> run-real.sh <script.cjs>
# The real stack of batch 3.3 with another model of the same free route, set inside the disposable
# container only (the built-in default, big-pickle, had used up its free limit on the day).
set -eu
D=$(dirname "$(readlink -f "$0")"); SP=${SP:?}; MODEL=${MODEL:-opencode/deepseek-v4.1-flash-free}
T="$SP/stack-model"; mkdir -p "$T/e05-batch-02-1/tests" "$T/e05-batch-03-3/tests"
sed "s#^cd /work\$#mkdir -p /work/home/.config/opencode \&\& echo '{\"model\":\"$MODEL\"}' > /work/home/.config/opencode/opencode.json\ncd /work#" \
  "$D/../../e05-batch-02-1/tests/stack-real.sh" > "$T/e05-batch-02-1/tests/stack-real.sh"
R=$(readlink -f "$D/../../../..")
sed "s#^D=.*#D=$D/../../e05-batch-03-3/tests; R=$R; SP=\${SP:?}; STACKS=$T/e05-batch-02-1/tests#; s#\$D/../../e05-batch-02-1/tests/\$stack:#\$STACKS/\$stack:#" \
  "$D/../../e05-batch-03-3/tests/run.sh" > "$T/e05-batch-03-3/tests/run.sh"
exec bash "$T/e05-batch-03-3/tests/run.sh" real "../../e05-batch-04-2/tests/$1"
