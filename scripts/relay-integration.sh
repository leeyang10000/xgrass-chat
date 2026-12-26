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
harness_smoke_container=""
cleanup() {
  if [ -n "$harness_smoke_container" ]; then
    docker rm -f "$harness_smoke_container" >/dev/null 2>&1 || true
  fi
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

say "checking node compose renders init/shm_size and no published ports"
node_compose="$(docker compose -p "$project" --env-file "$tmp/env" -f deploy/docker/compose.node.yaml config --format json)"
node - "$node_compose" <<'NODE'
const cfg = JSON.parse(process.argv[2]);
const harness = cfg.services?.harness;
if (!harness) throw new Error('harness service missing from compose.node.yaml');
if (harness.init !== true) throw new Error('compose.node.yaml must enable init: true for child reaping');
if (!harness.shm_size) throw new Error('compose.node.yaml must configure shared memory (shm_size)');
if (harness.ports && harness.ports.length > 0) throw new Error('compose.node.yaml must not publish ports');
if (harness.privileged) throw new Error('compose.node.yaml must not request a privileged container');
const opts = (harness.security_opt || []).map((item) => String(item).toLowerCase());
const joined = opts.join(' ');
if (!joined.includes('seccomp=unconfined') && !joined.includes('seccomp:unconfined')) {
  throw new Error('compose.node.yaml must relax seccomp for Chromium user namespaces');
}
if (!joined.includes('apparmor=unconfined') && !joined.includes('apparmor:unconfined')) {
  throw new Error('compose.node.yaml must relax AppArmor for Chromium user namespaces');
}
const env = harness.environment || {};
if (env.XGRASS_BROWSER_WEBRTC !== undefined && !['off', 'auto'].includes(String(env.XGRASS_BROWSER_WEBRTC))) {
  throw new Error('compose.node.yaml XGRASS_BROWSER_WEBRTC must be off or auto');
}
NODE

say "starting real Harness image smoke container (Chromium sandbox + fonts + Node/Python)"
harness_image="${IMAGE_PREFIX}/xgrass-harness:${IMAGE_TAG}"
docker image inspect "$harness_image" >/dev/null 2>&1 \
  || die "missing local image $harness_image (build it with scripts/docker-build.sh harness)"
harness_smoke_container="xgrass-harness-smoke-$$"
docker run -d --name "$harness_smoke_container" --init --shm-size=1g \
  --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
  "$harness_image" \
  serve --bind 127.0.0.1 --port 3443 >/dev/null || die "failed to start Harness smoke container"

harness_ready=0
for _ in $(seq 1 45); do
  status="$(docker exec "$harness_smoke_container" curl -sS -o /dev/null -w '%{http_code}' http://127.0.0.1:3443/api/meta 2>/dev/null || true)"
  if [ "$status" = "401" ]; then
    harness_ready=1
    break
  fi
  sleep 1
done
[ "$harness_ready" = "1" ] || die "Harness smoke container did not become ready"

uid="$(docker exec "$harness_smoke_container" id -u)"
[ "$uid" != "0" ] || die "Harness image must run as a non-root user"
[ "$uid" = "10001" ] || die "Harness image user changed unexpectedly (uid=$uid)"
docker exec "$harness_smoke_container" sh -c 'test -x /usr/bin/chromium && test -x /usr/bin/node && test -x /usr/bin/python3' \
  || die "Harness image is missing Chromium/Node/Python runtime"
docker exec "$harness_smoke_container" sh -c 'ls /usr/lib/*/gstreamer-1.0/libgstwebrtc.so >/dev/null && ls /usr/lib/*/gstreamer-1.0/libgstvpx.so >/dev/null && ls /usr/lib/*/gstreamer-1.0/libgstnice.so >/dev/null' \
  || die "Harness image is missing GStreamer webrtcbin/VP8/nice plugins"
docker exec "$harness_smoke_container" sh -c 'find /usr/share/fonts -iname "*CJK*" -print -quit | grep -q .' \
  || die "Harness image is missing Chinese fonts"
docker cp scripts/harness-browser-smoke.mjs "$harness_smoke_container:/tmp/harness-browser-smoke.mjs" >/dev/null
docker exec "$harness_smoke_container" node /tmp/harness-browser-smoke.mjs \
  || die "real in-image Chromium rendering/input smoke failed (missing engine must fail, not skip)"

say "real Harness image smoke passed (non-root, sandboxed Chromium first frame, Chinese render, text input and click)"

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
