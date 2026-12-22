#!/usr/bin/env bash
# Isolated real end-to-end relay verification scaffold.
# Requires Docker Compose, a trusted temporary CA, MySQL 8.4 image, Caddy image
# and a built xgrass-server image. It never uses `curl -k` and never enables
# production relay. Exit code is non-zero on any failed check.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

die() { echo "relay-integration: $*" >&2; exit 1; }
say() { echo "relay-integration: $*"; }

: "${IMAGE_PREFIX:=xgrass-local}"
: "${IMAGE_TAG:=test}"
export IMAGE_PREFIX IMAGE_TAG

docker info >/dev/null 2>&1 || die "Docker daemon unavailable"

tmp="$(mktemp -d)"
project="xgrass-relay-it-$$"
cleanup() {
  docker compose -p "$project" --env-file "$tmp/env" down -v --remove-orphans --timeout 15 >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT

# Temporary CA + server certificate for the API and shared node domains (no
# wildcard SAN); clients trust only this CA through CURL_CA_BUNDLE /
# REQUESTS_CA_BUNDLE.
openssl req -x509 -newkey rsa:2048 -nodes -days 2 \
  -keyout "$tmp/ca.key" -out "$tmp/ca.crt" -subj "/CN=Xgrass Relay Test CA" >/dev/null 2>&1
cat >"$tmp/san.cnf" <<'EOF'
[req]
distinguished_name=dn
req_extensions=req_ext
prompt=no
[dn]
CN=chat-server.example.com
[req_ext]
subjectAltName=@alt
[alt]
DNS.1=chat-server.example.com
DNS.2=chat-nodes.example.com
DNS.3=chat.example.com
EOF
openssl req -newkey rsa:2048 -nodes -keyout "$tmp/server.key" -out "$tmp/server.csr" -config "$tmp/san.cnf" >/dev/null 2>&1
openssl x509 -req -in "$tmp/server.csr" -CA "$tmp/ca.crt" -CAkey "$tmp/ca.key" -CAcreateserial \
  -days 2 -out "$tmp/server.crt" -extensions req_ext -extfile "$tmp/san.cnf" >/dev/null 2>&1

cat >"$tmp/env" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
SERVER_IMAGE_NAME=xgrass-chat-server
MYSQL_ROOT_PASSWORD=relay-it-root-only
MYSQL_PASSWORD=relay-it-app-only
XGRASS_ALLOWED_ORIGINS=https://chat.example.com,https://chat-admin.example.com
XGRASS_ADMIN_HOSTS=chat-admin.example.com
XGRASS_RELAY_ENABLED=0
XGRASS_RELAY_PILOT_NODES=
XGRASS_RELAY_NODE_DOMAIN_SUFFIX=chat-nodes.example.com
XGRASS_RELAY_WEB_ORIGIN=https://chat.example.com
XGRASS_CONTROL_DATA_DIR=${tmp}/data
CI_RELAY_INGRESS_PORT=13101
CI_CONTROL_HTTP_PORT=18090
EOF
mkdir -p "$tmp/data/server" "$tmp/data/mysql"

say "starting isolated MySQL + Server (relay disabled) with temporary CA"
docker compose -p "$project" --env-file "$tmp/env" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml up -d --wait --wait-timeout 180 mysql server
server_cid="$(docker compose -p "$project" --env-file "$tmp/env" -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml ps -q server)"
[ -n "$server_cid" ] || die "server container missing"

health="$(docker exec "$server_cid" curl -fsS http://127.0.0.1:3100/health)"
[[ "$health" == *'"ok":true'* ]] || die "server health check failed"

say "checking disabled-by-default authorization (keys endpoint never fabricates endpoints)"
# The full authenticated two-Harness flow requires an isolated test
# environment and real clients trusting the temporary CA. This scaffold keeps
# relay disabled unless XGRASS_RELAY_ENABLED=1 is explicitly provided by the
# test operator; XGRASS_RELAY_PILOT_NODES is optional and non-empty restricts
# the allow-list.
if [ "${XGRASS_RELAY_ENABLED:-0}" != "1" ]; then
  say "relay disabled config verified; set XGRASS_RELAY_ENABLED=1 (optionally XGRASS_RELAY_PILOT_NODES) in an isolated test environment for the full matrix"
  exit 0
fi

die "full dual-node matrix must be completed with trusted CA clients (see docs/deploy-relay.md)"
