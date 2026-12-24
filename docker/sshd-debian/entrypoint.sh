#!/usr/bin/env bash
set -euo pipefail

if [ "${ENABLE_INTERNAL_HTTP:-0}" = "1" ]; then
  mkdir -p /tmp/internal-http
  printf 'KITESSH-INTERNAL-OK\n' > /tmp/internal-http/index.html
  python3 -m http.server 8080 --bind 127.0.0.1 --directory /tmp/internal-http >/dev/null 2>&1 &
fi

exec /usr/sbin/sshd -D -e
