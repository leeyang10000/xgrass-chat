#!/usr/bin/env bash
# Isolated Docker smoke checks for the native relay control plane and static SPA images.
# Requires Docker + Compose >= 2.24, locally available Server/Web/Admin images and curl.
# Never enables relay for production here; relay authorization is separate.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
# shellcheck source=scripts/docker-engine.sh
. "$ROOT/scripts/docker-engine.sh"
if [[ "${XGRASS_ALLOW_DOCKER_DESKTOP:-}" != 1 ]]; then
  xgrass_docker_reexec_if_windows "scripts/docker-smoke.sh" "$@"
fi
xgrass_docker_require_linux_engine

die() { echo "docker-smoke: $*" >&2; exit 1; }
say() { echo "docker-smoke: $*"; }

IMAGE_PREFIX="${IMAGE_PREFIX:-xgrass-local}"
IMAGE_TAG="${IMAGE_TAG:-test}"
export IMAGE_PREFIX IMAGE_TAG
SERVER_IMAGE="${IMAGE_PREFIX}/xgrass-server:${IMAGE_TAG}"
WEB_IMAGE="${IMAGE_PREFIX}/xgrass-chat-web:${IMAGE_TAG}"
ADMIN_IMAGE="${IMAGE_PREFIX}/xgrass-chat-admin:${IMAGE_TAG}"
CADDY_IMAGE="${CADDY_IMAGE:-caddy:2-alpine}"
MYSQL_IMAGE="${MYSQL_IMAGE:-mysql:8.4}"
command -v curl >/dev/null 2>&1 || die "curl is required for edge smoke checks"
for image in "$SERVER_IMAGE" "$WEB_IMAGE" "$ADMIN_IMAGE"; do
  docker image inspect "$image" >/dev/null 2>&1 || die "missing local image $image (build it first)"
done

tmp="$(mktemp -d)"
if command -v cygpath >/dev/null 2>&1; then
  tmp="$(cygpath -m "$tmp")"
fi
project="xgrass-smoke-$$"
cleanup() {
  docker compose -p "$project" --env-file "$tmp/env.control" \
    -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml down -v --remove-orphans --timeout 10 >/dev/null 2>&1 || true
  rm -rf "$tmp"
}
trap cleanup EXIT

cat >"$tmp/env.control" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
SERVER_IMAGE_NAME=xgrass-server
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
CI_WEB_HTTP_PORT=18091
CI_ADMIN_HTTP_PORT=18092
EOF
mkdir -p "$tmp/data/server" "$tmp/data/mysql"

say "validating compose render (no frps/FRP ports, private ingress loopback only, split SPA upstreams)"
json="$(docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml config --format json)"
node - "$json" <<'NODE'
const cfg = JSON.parse(process.argv[2]);
const services = cfg.services || {};
if (services.frps) throw new Error('legacy frps service must not exist');
const serverEnv = services.server.environment || {};
if (serverEnv.XGRASS_RELAY_ENABLED !== '0') throw new Error('smoke env must keep relay off');
if (serverEnv.XGRASS_UI_DIR || serverEnv.XGRASS_ADMIN_DIR) throw new Error('server must not receive SPA dir env');
const caddyEnv = services.caddy?.environment || {};
if (caddyEnv.CHAT_UPSTREAM !== 'server:3100') throw new Error('Caddy API/health upstream must point to server:3100');
if (caddyEnv.CHAT_WEB_UPSTREAM !== 'web:80') throw new Error('Caddy Web upstream must point to web:80');
if (caddyEnv.CHAT_ADMIN_UPSTREAM !== 'admin:80') throw new Error('Caddy Admin upstream must point to admin:80');
if (caddyEnv.CHAT_RELAY_UPSTREAM !== 'server:3101') throw new Error('Caddy relay upstream must point to private ingress 3101');
const ports = [];
for (const [name, svc] of Object.entries(services)) {
  for (const p of svc.ports || []) ports.push({ name, target: String(p.target), host: String(p.host_ip || ''), published: String(p.published) });
}
if (!ports.some(p => p.name === 'server' && p.host === '127.0.0.1' && p.target === '3101')) throw new Error('private relay ingress must map 127.0.0.1:3101');
if (!ports.some(p => p.name === 'web' && p.host === '127.0.0.1' && p.target === '80')) throw new Error('Web static image must map loopback :80');
if (!ports.some(p => p.name === 'admin' && p.host === '127.0.0.1' && p.target === '80')) throw new Error('Admin static image must map loopback :80');
if (services.web?.depends_on?.server || services.admin?.depends_on?.server) throw new Error('static SPA services must not depend on Server');
if (ports.some(p => p.target === '7000' || p.published === '7000' || p.target === '18080' || p.published === '18080')) throw new Error('legacy FRP ports must not be published');
NODE

say "verifying server image contains no FRP binaries or bundled SPA"
docker run --rm --entrypoint sh "$SERVER_IMAGE" -c \
  'test -x /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/frpc && test ! -e /usr/local/bin/frps && test ! -e /app/ui && test ! -e /app/admin && test ! -e /app/ui/index.html && test ! -e /app/admin/index.html && test -s /app/LICENSE && test -s /app/NOTICE && test -s /app/THIRD_PARTY_NOTICES.md'

say "verifying static Web/Admin images contain built SPA and run non-root"
for pair in "web:$WEB_IMAGE" "admin:$ADMIN_IMAGE"; do
  name="${pair%%:*}"
  image="${pair#*:}"
  docker run --rm --entrypoint sh "$image" -c \
    'test -s /srv/index.html && test "$(id -u)" != "0" && test -s /etc/caddy/Caddyfile' \
    || die "$name image check failed"
done

say "verifying Web image ships PWA files and Admin image does not"
docker run --rm --entrypoint sh "$WEB_IMAGE" -c \
  'test -s /srv/sw.js && test -s /srv/manifest.webmanifest && test -s /srv/pwa-192.png && test -s /srv/pwa-512.png' \
  || die "web image PWA file check failed"
docker run --rm --entrypoint sh "$ADMIN_IMAGE" -c 'test ! -e /srv/sw.js' \
  || die "admin image must not contain /srv/sw.js"

say "starting isolated MySQL + Server + static Web/Admin + Caddy (no public ports)"
docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml \
  up -d --wait --wait-timeout 180 mysql server web admin caddy

server_cid="$(docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml ps -q server)"
web_cid="$(docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml ps -q web)"
admin_cid="$(docker compose -p "$project" --env-file "$tmp/env.control" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml ps -q admin)"
[ -n "$server_cid" ] || die "server container missing"
[ -n "$web_cid" ] || die "web container missing"
[ -n "$admin_cid" ] || die "admin container missing"
health="$(docker exec "$server_cid" curl -fsS http://127.0.0.1:3100/health)"
[[ "$health" == *'"ok":true'* ]] || die "server health failed"
if docker exec "$server_cid" curl -fsS http://127.0.0.1:3100/internal/frp-plugin >/dev/null 2>&1; then
  die "legacy FRP plugin route must not exist"
fi

spa_response="$(docker exec "$server_cid" curl -sS -w '\n%{http_code}' http://127.0.0.1:3100/some/spa/route)"
spa_status="${spa_response##*$'\n'}"
spa_body="${spa_response%$'\n'*}"
[ "$spa_status" = "404" ] || die "server must return 404 for non-API routes (got $spa_status)"
[[ "$spa_body" == *'ui_not_found'* ]] || die "server no-SPA response must be ui_not_found"

wait_static_index() {
  local port="$1" path="$2" body=""
  for _ in $(seq 1 30); do
    if body="$(curl -fsS "http://127.0.0.1:${port}${path}")" && [[ "$body" == *'id="root"'* ]]; then
      return 0
    fi
    sleep 1
  done
  return 1
}

web_port="${CI_WEB_HTTP_PORT:-18091}"
admin_port="${CI_ADMIN_HTTP_PORT:-18092}"
wait_static_index "$web_port" / || die "web static image did not serve index.html"
wait_static_index "$admin_port" / || die "admin static image did not serve index.html"
wait_static_index "$web_port" /v1/__probe__ || die "web static image must not proxy /v1"
wait_static_index "$admin_port" /v1/__probe__ || die "admin static image must not proxy /v1"

say "verifying edge Caddy splits SPA GET/HEAD from /v1 upstreams"
edge="http://127.0.0.1:${CI_CONTROL_HTTP_PORT:-18090}"
for _ in $(seq 1 30); do
  if curl -fsS -H 'Host: chat.example.com' "$edge/" >/dev/null 2>&1; then
    break
  fi
  sleep 1
done
for host in chat.example.com chat-admin.example.com; do
  for path in / /some/spa/route; do
    body="$(curl -fsS -H "Host: $host" "$edge$path")" || die "$host$path edge SPA fetch failed"
    [[ "$body" == *'id="root"'* ]] || die "$host$path did not return the static SPA index"
  done
  headers_file="$tmp/${host}.headers"
  index_file="$tmp/${host}.index.html"
  curl -fsS -D "$headers_file" -o "$index_file" -H "Host: $host" "$edge/" \
    || die "$host index.html fetch failed"
  grep -qi '^cache-control:.*no-store' "$headers_file" || die "$host index.html must be Cache-Control: no-store"
  api_body="$tmp/${host}.api.json"
  api_code="$(curl -sS -o "$api_body" -w '%{http_code}' -H "Host: $host" "$edge/v1/__smoke_missing__")"
  [ "$api_code" = "404" ] || die "$host /v1/* must be proxied to Server (got $api_code)"
  grep -q 'unknown control-plane API route' "$api_body" || die "$host /v1/* did not reach Server"
  if grep -q 'id="root"' "$api_body"; then
    die "$host /v1/* fell through to the static SPA"
  fi
done

say "verifying edge serves PWA manifest and minimal service worker on chat.example.com"
for pwa_path in /sw.js /manifest.webmanifest; do
  pwa_headers="$tmp/web${pwa_path//\//_}.headers"
  pwa_body="$tmp/web${pwa_path//\//_}.body"
  curl -fsS -D "$pwa_headers" -o "$pwa_body" -H 'Host: chat.example.com' "$edge$pwa_path" \
    || die "edge fetch failed for $pwa_path"
  if grep -q 'id="root"' "$pwa_body"; then
    die "edge $pwa_path fell through to the static SPA"
  fi
  grep -qi '^cache-control:.*no-cache' "$pwa_headers" || die "edge $pwa_path must be Cache-Control: no-cache"
  if grep -qi '^cache-control:.*no-store' "$pwa_headers"; then
    die "edge $pwa_path must not be Cache-Control: no-store"
  fi
done
grep -q 'skipWaiting' "$tmp/web_sw.js.body" || die "edge sw.js must contain skipWaiting"
grep -qi '^content-type:.*javascript' "$tmp/web_sw.js.headers" || die "edge sw.js must be served with a JavaScript Content-Type"
grep -q '"short_name"' "$tmp/web_manifest.webmanifest.body" || die "edge manifest must contain short_name"
grep -Eqi '^content-type:.*(manifest|json)' "$tmp/web_manifest.webmanifest.headers" \
  || die "edge manifest must be served with a manifest or JSON Content-Type"

say "smoke passed (split SPA static upstreams; relay defaults off; enable only via separate approved configuration)"
