#!/usr/bin/env bash
# Checks the UI image: starts it, asks the URLs the cluster sends to it (and a few it must refuse), compares status
# codes and headers. Usage: scripts/check-image.sh <image> [port]. Exits non-zero at the first failure.
set -euo pipefail

image=${1:?usage: scripts/check-image.sh <image> [port]}
port=${2:-18080}
base="http://127.0.0.1:$port"
container=$(docker run -d --rm -p "$port:8080" "$image")
trap 'docker stop "$container" >/dev/null' EXIT

for _ in $(seq 50); do curl -fs "$base/healthz" >/dev/null && break; sleep 0.2; done

fail() { echo "FAIL: $*" >&2; exit 1; }
# status <path> [curl args…]: the response's status code.
status() { local path=$1; shift; curl -s -o /dev/null -w '%{http_code}' "$@" "$base$path"; }
# header <path> <name> [curl args…]: the value of one response header (empty if missing).
header() { local path=$1 name=$2; shift 2; curl -s -o /dev/null -D - "$@" "$base$path" | tr -d '\r' | awk -v n="$(echo "$name" | tr A-Z a-z)" -F': ' 'tolower($1)==n {print $2}'; }
expect_status() { local got; got=$(status "$1"); [ "$got" = "$2" ] || fail "$1: status $got, expected $2"; echo "ok  $1 → $2"; }
# expect_header <path> <name> <glob> [curl args…]
expect_header() { local path=$1 name=$2 want=$3 got; shift 3; got=$(header "$path" "$name" "$@"); [[ "$got" == $want ]] || fail "$path: $name '$got', expected $want"; echo "ok  $path $name: $got"; }

expect_status /healthz 200

# Page URLs: index.html, never cached, also with dots in the path or the query.
for page in / /mtg/inventory?q=a.b /login/reset/abc/def.ghi /mtg/orders/5; do
  expect_status "$page" 200
  expect_header "$page" Content-Type "text/html*"
  expect_header "$page" Cache-Control "no-cache"
  curl -s "$base$page" | grep -q '<div id="root">' || fail "$page: not index.html"
done

# Hashed assets: a year, immutable; a missing one is a 404 (the stale-chunk reload depends on it).
asset=$(curl -s "$base/" | grep -o '/static/ui/assets/[^"]*\.js' | head -1)
[ -n "$asset" ] || fail "no script in index.html"
expect_status "$asset" 200
expect_header "$asset" Cache-Control "*max-age=31536000*immutable*"
expect_header "$asset" Content-Encoding "gzip" -H "Accept-Encoding: gzip"
expect_status /static/ui/assets/missing-abc123.js 404
# A 404 is never cached: a chunk missing now (a rollback, the other pod) must load once it exists.
cc=$(header /static/ui/assets/missing-abc123.js Cache-Control); [[ "$cc" != *max-age* ]] || fail "missing asset cached: $cc"
cc=$(header /static/ui/missing.svg Cache-Control); [[ "$cc" != *max-age* ]] || fail "missing file cached: $cc"
echo "ok  404s are not cached"

# Files without a hash: short cache.
expect_status /static/ui/favicon.svg 200
cc=$(header /static/ui/favicon.svg Cache-Control); [[ "$cc" != *immutable* ]] || fail "favicon.svg cached as immutable"
cc=$(header /static/ui/index.html Cache-Control); [[ "$cc" != *immutable* ]] || fail "index.html cached as immutable"
echo "ok  favicon.svg and index.html not immutable"
fav=$(status /favicon.ico); [[ "$fav" =~ ^(200|301|302|307|308)$ ]] || fail "/favicon.ico: $fav"; echo "ok  /favicon.ico → $fav"

# Django's paths, if they ever reach this container: a 404, not the app.
for path in /api/me/ /admin/ /media/x.png /static/admin/css/base.css; do expect_status "$path" 404; done

# Headers.
server=$(header / Server); [[ "$server" != *[0-9]* ]] || fail "Server header shows a version: $server"; echo "ok  Server: $server"
expect_header / X-Content-Type-Options nosniff
expect_header "$asset" X-Content-Type-Options nosniff

# nginx workers follow the container's CPU limit, not the node's cores (memory limit 64Mi).
workers=$(docker run --rm --cpus 1 --entrypoint sh "$image" -c '/docker-entrypoint.sh nginx -T 2>/dev/null | grep -m1 "^worker_processes"')
[[ "$workers" == "worker_processes  1;" || "$workers" == "worker_processes 1;" ]] || fail "worker_processes with --cpus 1: '$workers'"
echo "ok  $workers with --cpus 1"

echo "all checks passed"
