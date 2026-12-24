for m in $(python3 $SP/mut-e02.py list .); do
  echo "=== $m"; NAME=mut MUTATE="python3 $SP/mut-e02.py $m ." timeout 500 bash $SP/suite.sh "--lib" "--bins" "--test lifecycle" 2>&1 | grep -E "FAILED|panicked|TOTAL|BUILD|NOT_APPLIED|^error" | cut -c1-170 | sort -u | head -8
done
