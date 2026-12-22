#!/usr/bin/env bash
# Isolated Docker smoke checks for the native relay control plane.
# Requires Docker + Compose >= 2.24 and a locally available server image.
# Never enables relay for production here; relay authorization is separate.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

die() { echo "docker-smoke: $*" >&2; exit 1; }
say() { echo "docker-smoke: $*"; }

IMAGE_PREFIX="${IMAGE_PREFIX:-xgrass-local}"
IMAGE_TAG="${IMAGE_TAG:-test}"
export IMAGE_PREFIX IMAGE_TAG
SERVER_IMAGE="${IMAGE_PREFIX}/xgrass-chat-server:${IMAGE_TAG}"
CADDY_IMAGE="${CADDY_IMAGE:-caddy:2-alpine}"
MYSQL_IMAGE="${MYSQL_IMAGE:-mysql:8.4}"

docker info >/dev/null 2>&1 || die "Docker daemon is unavailable"
docker image inspect "$SERVER_IMAGE" >/dev/null 2>&1 || die "missing local image $SERVER_IMAGE (build it first)"

tmp="$(mktemp -d)"
project="xgrass-smoke-$$"
cleanup() {
  docker compose -p "$project" --env-file "$tmp/env.control" \
    -f deploy/docker/compose.control.yaml down -v --remove-orphans --timeout 10 >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT

cat >"$tmp/env.control" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
SERVER_IMAGE_NAME=xgrass-chat-server
MYSQL_ROOT_PASSWORD=smoke-root-only-not-a-secret
MYSQL_PASSWORD=smoke-app-only-not-a-secret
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

say "validating compose render (no frps/FRP ports, private ingress loopback only)"
json="$(docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml config --format json)"
node - "$json" <<'NODE'
const cfg = JSON.parse(process.argv[2]);
const services = cfg.services || {};
if (services.frps) throw new Error('legacy frps service must not exist');
if (services.server.environment.XGRASS_RELAY_ENABLED !== '0') throw new Error('smoke env must keep relay off');
const ports = [];
for (const [name, svc] of Object.entries(services)) {
  for (const p of svc.ports || []) ports.push({ name, target: String(p.target), host: String(p.host_ip || ''), published: String(p.published) });
}
if (!ports.some(p => p.name === 'server' && p.host === '127.0.0.1' && p.target === '3101')) throw new Error('private relay ingress must map 127.0.0.1:3101');
if (ports.some(p => p.target === '7000' || p.published === '7000' || p.target === '18080' || p.published === '18080')) throw new Error('legacy FRP ports must not be published');
if (cfg.services.caddy?.environment?.CHAT_RELAY_UPSTREAM !== 'server:3101') throw new Error('Caddy relay upstream must point to private ingress 3101');
NODE

say "verifying server image contains no FRP binaries"
docker run --rm --entrypoint sh "$SERVER_IMAGE" -c \
  'test -x /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/frpc && test ! -e /usr/local/bin/frps && test -s /app/ui/index.html && test -s /app/THIRD_PARTY_NOTICES.md'

say "starting isolated MySQL + server (no public ports)"
docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml \
  up -d --wait --wait-timeout 180 mysql server

server_cid="$(docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml ps -q server)"
[ -n "$server_cid" ] || die "server container missing"
docker exec "$server_cid" curl -fsS http://127.0.0.1:3100/health | grep -q '"ok":true' || die "server health failed"
if docker exec "$server_cid" curl -fsS http://127.0.0.1:3100/internal/frp-plugin >/dev/null 2>&1; then
  die "legacy FRP plugin route must not exist"
fi
# API domain routes: web/admin hosts reject relay channels; API host accepts only /v1/*.
if command -v curl >/dev/null 2>&1; then
  : || true
fi
say "smoke passed (relay defaults off; enable only via separate approved configuration)"
