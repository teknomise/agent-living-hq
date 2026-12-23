export CPUS=6
MUTATE="python3 $SP/mutate.py $1 ." NAME=mut-$1 TARGET=$SP/mt/lane1 ARGS="-- $2" $SP/suite.sh "--test commands" > $SP/mt/$1.log 2>&1
echo "$1 | $(/bin/grep -E '^TOTAL|BUILD|MUTATION' $SP/mt/$1.log | tail -1) | $(/bin/grep -oE '^test [a-z0-9_]+ .*FAILED' $SP/mt/$1.log | cut -d' ' -f2 | tr '\n' ' ')"
