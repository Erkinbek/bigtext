#!/usr/bin/env bash
# Waits for a running `bigtext --self-test` (its process id is $1, its report and app.log are in
# the current folder) and fails unless the report is there with no failed check. Failures become
# annotations, which the run's page shows without opening the log.
set -u
pid="$1"
for _ in $(seq 600); do
  kill -0 "$pid" 2> /dev/null || break
  sleep 1
done
if kill -0 "$pid" 2> /dev/null; then
  echo "::error::The self-test did not end in 10 minutes"
  kill "$pid"
fi
if [ ! -s self-test-report.txt ]; then
  echo "::error::The self-test left no report"
  tail -c 3000 app.log
  exit 1
fi
head -n 1 self-test-report.txt
if grep '^\[FAIL\]' self-test-report.txt > failed.txt; then
  sed 's/%/%25/g; s/^/::error::/' failed.txt
  exit 1
fi
head -n 1 self-test-report.txt | grep -qE 'self-test: [1-9][0-9]* passed, 0 failed'
