#!/usr/bin/env bash
set -euo pipefail

app=$1
test_home=$(mktemp -d)
HOME="$test_home" XDG_CONFIG_HOME="$test_home/config" "$app" >"$test_home/app.log" 2>&1 &
pid=$!
cleanup() {
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  cat "$test_home/app.log"
  rm -rf -- "$test_home"
}
trap cleanup EXIT

for attempt in {1..25}; do
  kill -0 "$pid"
  if curl --max-time 1 -fsS http://127.0.0.1:7331/api/ping | grep -q Papyrus; then
    sleep 2
    kill -0 "$pid"
    exit 0
  fi
  sleep 1
done
exit 1
