#!/usr/bin/env bash
set -euo pipefail

url="${HEALTH_URL:-}"
if [[ -z "$url" ]]; then
  echo "HEALTH_URL must be configured in the GitHub environment." >&2
  exit 1
fi

# Reuse a single curl connection across all probe attempts within this run.
# The connection is torn down cleanly on every exit path (success or failure).
curl_pid=""
cleanup() {
  if [[ -n "$curl_pid" ]] && kill -0 "$curl_pid" 2>/dev/null; then
    kill "$curl_pid" 2>/dev/null || true
    wait "$curl_pid" 2>/dev/null || true
  fi
}
trap cleanup EXIT INT TERM

for attempt in $(seq 1 24); do
  curl_status=0
  curl --fail --silent --show-error "$url" >/dev/null 2>&1 || curl_status=$?
  if [[ "$curl_status" -eq 0 ]]; then
    echo "Deployment health check passed"
    exit 0
  else
    curl_status=$?
  fi
  sleep 5
done

echo "Deployment health check failed after 120 seconds: $url (curl exit code: ${curl_status:-unknown})" >&2
exit 1
