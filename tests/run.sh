#!/usr/bin/env bash
set -euo pipefail
tests=$(cd "$(dirname "$0")" && pwd)
log=/var/tmp/talk-tests-$(date +%Y%m%d-%H%M%S)
mkdir -p "$log"
names=$(sed -n 's/^    def \(test_[a-z_]*\).*/\1/p' "$tests/test_talk.py")
export PYTHONPATH=$tests log
# shellcheck disable=SC2016
if echo "$names" | xargs -P "$(nproc)" -I{} sh -c 'python3 -W ignore -m unittest test_talk.TalkTest.{} > "$log/{}" 2>&1 || { echo "FAILED {}"; exit 1; }'; then
  echo "all $(echo "$names" | wc -l) passed"
else
  echo "logs: $log"
  exit 1
fi
