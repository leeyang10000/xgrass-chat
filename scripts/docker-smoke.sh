#!/usr/bin/env bash
# Docker acceptance smoke test for already-loaded xgrass images.
# Usage: IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/docker-smoke.sh
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

IMAGE_PREFIX="${IMAGE_PREFIX:-xgrass-local}"
IMAGE_TAG="${IMAGE_TAG:-test}"
if [[ "$IMAGE_PREFIX" == */ ]]; then
  echo "IMAGE_PREFIX must not end with '/'" >&2
  exit 1
fi
if [ -z "$IMAGE_PREFIX" ] || [ -z "$IMAGE_TAG" ]; then
  echo "IMAGE_PREFIX and IMAGE_TAG are required" >&2
  exit 1
fi

SERVER_IMAGE="${IMAGE_PREFIX}/xgrass-server:${IMAGE_TAG}"
FRPS_IMAGE="${IMAGE_PREFIX}/xgrass-frps:${IMAGE_TAG}"
HARNESS_IMAGE="${IMAGE_PREFIX}/xgrass-harness:${IMAGE_TAG}"
CADDY_IMAGE="caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0"
SMOKE_TOKEN="smoke-only-frps-token-not-a-secret"

say() { printf '[docker-smoke] %s\n' "$*"; }
die() { printf '[docker-smoke] ERROR: %s\n' "$*" >&2; exit 1; }

for tool in docker curl; do
  command -v "$tool" >/dev/null 2>&1 || die "missing required tool: $tool"
done
docker info >/dev/null 2>&1 || die "Docker daemon is not available"

compose_version="$(docker compose version --short 2>/dev/null | sed 's/^v//')"
if [[ "$compose_version" =~ ^([0-9]+)\.([0-9]+)\.([0-9]+) ]]; then
  cv_major="${BASH_REMATCH[1]}"
  cv_minor="${BASH_REMATCH[2]}"
  cv_patch="${BASH_REMATCH[3]}"
  if (( cv_major < 2 || (cv_major == 2 && (cv_minor < 24 || (cv_minor == 24 && cv_patch < 4))) )); then
    die "Docker Compose >= 2.24.4 is required for !override (found ${compose_version})"
  fi
else
  die "cannot parse Docker Compose version: ${compose_version}"
fi

for image in "$SERVER_IMAGE" "$FRPS_IMAGE" "$HARNESS_IMAGE"; do
  docker image inspect "$image" >/dev/null 2>&1 || die "image is not loaded: $image"
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/xgrass-docker-smoke.XXXXXX")"
ENV_CTL_PROD="$TMP_DIR/env.control.prod"
ENV_NODE_PROD="$TMP_DIR/env.node.prod"
ENV_CTL="$TMP_DIR/env.control"
ENV_NODE="$TMP_DIR/env.node"
CTL_CONFIG="$TMP_DIR/control-config.yaml"
NODE_CONFIG="$TMP_DIR/node-config.yaml"
CTL_CONFIG_CI="$TMP_DIR/control-config.ci.yaml"

CTL_PROJECT="xgrass-smoke-ctl-$$-$RANDOM"
NODE_PROJECT="xgrass-smoke-node-$$-$RANDOM"
CTL_CONFIG_PROJECT="xgrass-smoke-config-ctl-$$"
NODE_CONFIG_PROJECT="xgrass-smoke-config-node-$$"
VOL_CHECK="xgrass-smoke-vol-check-$$-$RANDOM"
VOL_OFFLINE="xgrass-smoke-vol-offline-$$-$RANDOM"
VOL_NODE="xgrass-smoke-vol-node-$$-$RANDOM"
OFFLINE_NAME="xgrass-smoke-offline-$$-$RANDOM"
NODE_NAME="xgrass-smoke-node-$$-$RANDOM"

PORT_BASE="${SMOKE_PORT_BASE:-$(( 20000 + (($$ * 7) % 2000) * 5 ))}"
CI_CONTROL_HTTP_PORT=$((PORT_BASE + 0))
CI_CONTROL_HTTPS_PORT=$((PORT_BASE + 1))
CI_FRP_BIND_PORT=$((PORT_BASE + 2))
CI_FRP_HTTPS_PORT=$((PORT_BASE + 3))

REDACT_EXPR='s/(xgd_|xfrp_|xgs_|xg_|xe_|xp_|xgb_)[A-Za-z0-9_-]+/\1<redacted>/g; s/(Bearer )[A-Za-z0-9_.-]+/\1<redacted>/g'

control() {
  docker compose -p "$CTL_PROJECT" --env-file "$ENV_CTL" \
    -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml "$@"
}
node_stack() {
  docker compose -p "$NODE_PROJECT" --env-file "$ENV_NODE" \
    -f deploy/docker/compose.node.yaml "$@"
}

cleanup() {
  local status=$?
  trap - EXIT
  set +e
  if [ "$status" -ne 0 ] && [ -f "$ENV_CTL" ]; then
    printf '[docker-smoke] FAILED (exit %s); sanitized diagnostics:\n' "$status" >&2
    control ps 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 20 >&2
    control logs --no-color --tail=40 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 80 >&2
    if [ -f "$ENV_NODE" ]; then
      node_stack ps 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 20 >&2
      node_stack logs --no-color --tail=40 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 80 >&2
    fi
  fi
  for name in "$OFFLINE_NAME" "$NODE_NAME"; do
    docker rm -f "$name" >/dev/null 2>&1
  done
  if [ -f "$ENV_CTL" ]; then
    control --profile frp down --volumes --remove-orphans --timeout 10 >/dev/null 2>&1
    docker compose -p "$CTL_PROJECT" --env-file "$ENV_CTL" \
      -f deploy/docker/compose.control.yaml down --volumes --remove-orphans --timeout 10 >/dev/null 2>&1
  fi
  if [ -f "$ENV_NODE" ]; then
    node_stack down --volumes --remove-orphans --timeout 10 >/dev/null 2>&1
  fi
  docker volume rm "$VOL_CHECK" "$VOL_OFFLINE" "$VOL_NODE" >/dev/null 2>&1
  rm -rf "$TMP_DIR"
  exit "$status"
}
trap cleanup EXIT

fetch_docker() {
  local network="$1" url="$2"; shift 2
  docker run --rm --network "$network" --entrypoint curl "$SERVER_IMAGE" \
    -sS --max-time 10 -w $'\n__SMOKE_META__%{http_code}|%{content_type}' "$@" "$url"
}
fetch_host() {
  local url="$1"; shift
  curl -sS --max-time 10 -w $'\n__SMOKE_META__%{http_code}|%{content_type}' "$@" "$url"
}
split_response() {
  local raw="$1"
  local meta="${raw##*$'\n'__SMOKE_META__}"
  RESP_STATUS="${meta%%|*}"
  RESP_CTYPE="${meta#*|}"
  RESP_BODY="${raw%$'\n'__SMOKE_META__*}"
}
expect_status() {
  [ "$RESP_STATUS" = "$1" ] || die "$2: expected HTTP $1, got $RESP_STATUS (type=$RESP_CTYPE)"
}
expect_json() {
  expect_status "$1" "$2"
  [[ "$RESP_CTYPE" == *application/json* ]] || die "$2: expected JSON content-type, got '$RESP_CTYPE'"
}
contains() {
  case "$1" in *"$2"*) ;; *) die "$3" ;; esac
}
not_contains() {
  case "$1" in *"$2"*) die "$3" ;; *) ;; esac
}
wait_healthy() {
  local cid="$1" label="$2" tries=0
  while [ "$tries" -lt 60 ]; do
    local status health
    status="$(docker inspect --format '{{.State.Status}}' "$cid" 2>/dev/null || true)"
    health="$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{end}}' "$cid" 2>/dev/null || true)"
    if [ "$status" = "running" ] && [ "$health" = "healthy" ]; then
      return 0
    fi
    tries=$((tries + 1))
    sleep 1
  done
  die "$label did not become healthy"
}
wait_meta_401() {
  local container="$1" tries=0 raw=""
  while [ "$tries" -lt 60 ]; do
    if raw="$(docker exec "$container" curl -sS --max-time 3 -w $'\n__SMOKE_META__%{http_code}|%{content_type}' http://127.0.0.1:3443/api/meta 2>/dev/null)"; then
      split_response "$raw"
      if [ "$RESP_STATUS" != "000" ] && [ -n "$RESP_STATUS" ]; then
        return 0
      fi
    fi
    if [ "$(docker inspect --format '{{.State.Running}}' "$container" 2>/dev/null || true)" != "true" ]; then
      die "harness container exited before becoming reachable"
    fi
    tries=$((tries + 1))
    sleep 0.5
  done
  die "harness did not answer on 127.0.0.1:3443 in time"
}

# ---------------------------------------------------------------------------
# 1. Compose config validation (production defaults + CI port replacement).
# ---------------------------------------------------------------------------
say "validating compose configuration and overrides"
cat >"$ENV_CTL_PROD" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
CONTROL_IP=127.0.0.1
FRP_IP=127.0.0.2
XGRASS_SITE_ADDRESS=control.example.com
XGRASS_ALLOWED_ORIGINS=https://control.example.com
XGRASS_FRP_ENABLED=0
XGRASS_FRP_ADDR=frps.example.com:7000
XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com
XGRASS_FRP_PUBLIC_SCHEME=https
XGRASS_FRPS_AUTH_TOKEN=${SMOKE_TOKEN}
EOF
cat >"$ENV_NODE_PROD" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
XGRASS_SERVER_URL=https://control.example.com
XGRASS_ALLOWED_ORIGINS=https://control.example.com
XGRASS_TLS_CERT=/etc/xgrass/certs/node.crt
XGRASS_TLS_KEY=/etc/xgrass/certs/node.key
EOF
docker compose -p "$CTL_CONFIG_PROJECT" --env-file "$ENV_CTL_PROD" \
  -f deploy/docker/compose.control.yaml config -q
docker compose -p "$CTL_CONFIG_PROJECT" --env-file "$ENV_CTL_PROD" \
  -f deploy/docker/compose.control.yaml --profile frp config -q
docker compose -p "$NODE_CONFIG_PROJECT" --env-file "$ENV_NODE_PROD" \
  -f deploy/docker/compose.node.yaml config -q
docker compose --env-file "$ENV_CTL_PROD" -f deploy/docker/compose.control.yaml --profile frp config >"$CTL_CONFIG"
docker compose --env-file "$ENV_NODE_PROD" -f deploy/docker/compose.node.yaml config >"$NODE_CONFIG"
grep -q '^name: xgrass-control$' "$CTL_CONFIG" || die "control compose project name must be xgrass-control"
grep -q '^name: xgrass-node$' "$NODE_CONFIG" || die "node compose project name must be xgrass-node"
grep -q 'published: "80"' "$CTL_CONFIG" || die "control compose must publish port 80"
grep -q 'published: "443"' "$CTL_CONFIG" || die "control compose must publish port 443"
grep -q 'published: "7000"' "$CTL_CONFIG" || die "frps must publish port 7000"
grep -q 'target: 8443' "$CTL_CONFIG" || die "frps must map :443 to container 8443"
if grep -q 'published:' "$NODE_CONFIG"; then
  die "node compose must not publish any host port"
fi
if grep -q 'docker.sock' "$NODE_CONFIG"; then
  die "node compose must not mount the Docker socket"
fi

cat >"$ENV_CTL" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
CONTROL_IP=127.0.0.1
FRP_IP=127.0.0.1
XGRASS_SITE_ADDRESS=http://:80
XGRASS_ALLOWED_ORIGINS=https://control.smoke.invalid
XGRASS_FRP_ENABLED=0
XGRASS_FRP_ADDR=frps.example.com:7000
XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com
XGRASS_FRP_PUBLIC_SCHEME=https
XGRASS_FRPS_AUTH_TOKEN=${SMOKE_TOKEN}
CI_CONTROL_HTTP_PORT=${CI_CONTROL_HTTP_PORT}
CI_CONTROL_HTTPS_PORT=${CI_CONTROL_HTTPS_PORT}
CI_FRP_BIND_PORT=${CI_FRP_BIND_PORT}
CI_FRP_HTTPS_PORT=${CI_FRP_HTTPS_PORT}
EOF
cat >"$ENV_NODE" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
XGRASS_SERVER_URL=
XGRASS_ALLOWED_ORIGINS=https://control.smoke.invalid
XGRASS_TLS_CERT=
XGRASS_TLS_KEY=
EOF
control config -q
control --profile frp config -q
node_stack config -q
control --profile frp config >"$CTL_CONFIG_CI"
if grep -Eq 'published: "(80|443|7000)"' "$CTL_CONFIG_CI"; then
  die "CI override leaked production ports"
fi
if grep -q 'host_ip: 0\.0\.0\.0' "$CTL_CONFIG_CI"; then
  die "CI override must bind loopback only"
fi
for port in "$CI_CONTROL_HTTP_PORT" "$CI_CONTROL_HTTPS_PORT" "$CI_FRP_BIND_PORT" "$CI_FRP_HTTPS_PORT"; do
  grep -q "published: \"${port}\"" "$CTL_CONFIG_CI" || die "CI override missing published port ${port}"
done
node_stack config | grep -q 'published:' && die "node compose rendered ports" || true

# ---------------------------------------------------------------------------
# 2. Image metadata, non-root, binaries and config tools.
# ---------------------------------------------------------------------------
say "checking image user, binaries, versions and built-in assets"
for pair in "server:$SERVER_IMAGE" "frps:$FRPS_IMAGE" "harness:$HARNESS_IMAGE"; do
  label="${pair%%:*}"
  image="${pair#*:}"
  user="$(docker image inspect --format '{{.Config.User}}' "$image")"
  [ "$user" = "10001:10001" ] || die "$label image must run as 10001:10001 (got '$user')"
  uid="$(docker run --rm --entrypoint id "$image" -u)"
  gid="$(docker run --rm --entrypoint id "$image" -g)"
  [ "$uid" = "10001" ] && [ "$gid" = "10001" ] || die "$label image effective uid/gid is not 10001"
done
for label_image in "server:$SERVER_IMAGE" "harness:$HARNESS_IMAGE"; do
  label="${label_image%%:*}"
  image="${label_image#*:}"
  stopsignal="$(docker image inspect --format '{{.Config.StopSignal}}' "$image")"
  [ "$stopsignal" = "SIGINT" ] || die "$label image STOPSIGNAL must be SIGINT (got '$stopsignal')"
done

docker run --rm --entrypoint sh "$SERVER_IMAGE" -c \
  'test -x /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/xgrass-harness && test ! -e /usr/local/bin/frpc && test ! -e /usr/local/bin/frps && test -s /app/ui/index.html && test -s /app/THIRD_PARTY_NOTICES.md'
docker run --rm --entrypoint sh "$FRPS_IMAGE" -c \
  'test -x /usr/local/bin/frps && test ! -e /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/xgrass-harness && test ! -e /usr/local/bin/frpc && test -s /app/THIRD_PARTY_NOTICES.md'
docker run --rm --entrypoint sh "$HARNESS_IMAGE" -c \
  'test -x /usr/local/bin/xgrass-harness && test -x /usr/local/bin/frpc && test ! -e /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/frps && test -s /app/built-in-apps/tasks/app/app.json && test -s /app/built-in-skills/app-development/SKILL.md && test -s /app/THIRD_PARTY_NOTICES.md'

frps_v="$(docker run --rm "$FRPS_IMAGE" -v 2>&1 | tr -d '\r' | tail -n 1)"
[ "$frps_v" = "0.72.1" ] || die "frps -v expected 0.72.1, got '$frps_v'"
frpc_v="$(docker run --rm --entrypoint /usr/local/bin/frpc "$HARNESS_IMAGE" -v 2>&1 | tr -d '\r' | tail -n 1)"
[ "$frpc_v" = "0.72.1" ] || die "frpc -v expected 0.72.1, got '$frpc_v'"
docker run --rm -e XGRASS_FRPS_AUTH_TOKEN="$SMOKE_TOKEN" \
  -v "$ROOT/deploy/docker/frps.toml:/etc/frp/frps.toml:ro" \
  "$FRPS_IMAGE" verify -c /etc/frp/frps.toml >/dev/null
docker run --rm -e XGRASS_SITE_ADDRESS=http://:80 \
  -v "$ROOT/deploy/docker/Caddyfile:/etc/caddy/Caddyfile:ro" \
  "$CADDY_IMAGE" caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile >/dev/null 2>&1

docker volume create "$VOL_CHECK" >/dev/null
for image in "$SERVER_IMAGE" "$HARNESS_IMAGE" "$FRPS_IMAGE"; do
  docker run --rm --entrypoint sh -v "$VOL_CHECK:/data" "$image" \
    -c 'test -w /data && test -w "$HOME" && touch /data/.smoke-write && rm /data/.smoke-write'
done
docker volume rm "$VOL_CHECK" >/dev/null

# ---------------------------------------------------------------------------
# 3. Isolated control stack with frps profile, probes, rebuild and persistence.
# ---------------------------------------------------------------------------
say "starting isolated control plane with frps profile"
control --profile frp up -d --wait --wait-timeout 120
server_cid="$(control ps -q server)"
caddy_cid="$(control ps -q caddy)"
frps_cid="$(control ps -q frps)"
[ -n "$server_cid" ] && [ -n "$caddy_cid" ] && [ -n "$frps_cid" ] || die "missing control containers"
[ "$(docker inspect --format '{{.State.Status}}' "$server_cid")" = "running" ] || die "server is not running"
[ "$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{end}}' "$server_cid")" = "healthy" ] || die "server is not healthy"
[ "$(docker inspect --format '{{.State.Status}}' "$caddy_cid")" = "running" ] || die "caddy is not running"
[ "$(docker inspect --format '{{.State.Status}}' "$frps_cid")" = "running" ] || die "frps is not running"
[ -z "$(docker port "$server_cid" 2>/dev/null || true)" ] || die "server must not publish host ports"
net_ctl="${CTL_PROJECT}_control"

raw="$(fetch_docker "$net_ctl" "http://server:3100/health")" || die "same-network probe to server:3100 failed"
split_response "$raw"
expect_json 200 "internal /health"
[ "$RESP_BODY" = '{"ok":true}' ] || die "internal /health body must be exactly {\"ok\":true}"

public="http://127.0.0.1:${CI_CONTROL_HTTP_PORT}"
raw="$(fetch_host "$public/")" || die "public GET / failed"
split_response "$raw"
expect_status 200 "public /"
[[ "$RESP_CTYPE" == *text/html* ]] || die "public / must be HTML (got '$RESP_CTYPE')"
contains "$RESP_BODY" '<div id="root">' "public / must serve the SPA index"
index_body="$RESP_BODY"

asset_path="$(printf '%s' "$index_body" | grep -oE '/assets/[A-Za-z0-9._-]+\.js' | head -n 1 || true)"
[ -n "$asset_path" ] || die "could not find built JS asset in index.html"
raw="$(fetch_host "$public$asset_path")" || die "public GET asset failed"
split_response "$raw"
expect_status 200 "public asset $asset_path"
[[ "$RESP_CTYPE" == *javascript* ]] || die "asset content-type must be JavaScript (got '$RESP_CTYPE')"
[ -n "$RESP_BODY" ] || die "asset body is empty"

raw="$(fetch_host "$public/favicon.svg")" || die "public GET favicon failed"
split_response "$raw"
expect_status 200 "public favicon.svg"
[[ "$RESP_CTYPE" == *svg* ]] || die "favicon content-type must be SVG (got '$RESP_CTYPE')"
contains "$RESP_BODY" '<svg' "favicon must be a real static file"

raw="$(fetch_host "$public/some/spa/deep/link")" || die "public SPA deep link failed"
split_response "$raw"
expect_status 200 "public SPA deep link"
[[ "$RESP_CTYPE" == *text/html* ]] || die "SPA deep link must be HTML"
contains "$RESP_BODY" '<div id="root">' "SPA deep link must fall back to index.html"

raw="$(fetch_host "$public/v1/unknown-smoke-route")" || die "public unknown API request failed"
split_response "$raw"
expect_json 404 "public unknown API"
contains "$RESP_BODY" '"code":"not_found"' "unknown API must return JSON 404 code not_found"
not_contains "$RESP_BODY" '<div id="root">' "unknown API must not fall back to SPA"

raw="$(fetch_host "$public/v1/auth/me")" || die "public protected API request failed"
split_response "$raw"
expect_json 401 "anonymous protected API"
contains "$RESP_BODY" '"code"' "anonymous protected API must return JSON error code"

for blocked_path in /internal /internal/frp-plugin /health; do
  raw="$(fetch_host "$public$blocked_path")" || die "public blocked $blocked_path request failed"
  split_response "$raw"
  expect_status 404 "public blocked $blocked_path"
  [[ "$RESP_CTYPE" != *application/json* ]] || die "public $blocked_path must be blocked at the edge, not proxied JSON"
  not_contains "$RESP_BODY" '<div id="root">' "blocked $blocked_path must not serve SPA"
  not_contains "$RESP_BODY" '"ok":true' "blocked $blocked_path must not expose health"
done
raw="$(fetch_host "$public/internal/frp-plugin" -X POST -H 'Content-Type: application/json' \
  --data '{"op":"Login","content":{"metas":{"xgrass_proxy":"smoke","xgrass_credential":"smoke"}}}')" \
  || die "public POST /internal/frp-plugin failed"
split_response "$raw"
expect_status 404 "public POST /internal/frp-plugin"
[[ "$RESP_CTYPE" != *application/json* ]] || die "public POST plugin must be blocked at the edge"
not_contains "$RESP_BODY" '"reject"' "public plugin route must not return plugin JSON"

raw="$(fetch_docker "$net_ctl" "http://server:3100/internal/frp-plugin" -X POST \
  -H 'Content-Type: application/json' \
  --data '{"op":"Login","content":{"metas":{"xgrass_proxy":"smoke-invalid","xgrass_credential":"smoke-invalid"}}}')" \
  || die "internal invalid plugin Login failed"
split_response "$raw"
expect_json 200 "internal invalid Login"
contains "$RESP_BODY" '"reject":true' "invalid Login must be rejected by the plugin"

say "verifying Server volume persistence across recreate"
code_out="$(control exec -T server xgrass-server enroll-code --ttl-minutes 5)"
code="$(printf '%s' "$code_out" | grep -oE 'xe_[A-Za-z0-9_-]+' | head -n 1 || true)"
unset code_out
[ -n "$code" ] || die "failed to obtain one-time enroll code"
old_server_cid="$server_cid"
control up -d --force-recreate --no-deps --wait --wait-timeout 120 server
server_cid="$(control ps -q server)"
[ "$server_cid" != "$old_server_cid" ] || die "server was not recreated"
wait_healthy "$server_cid" "recreated server"
persist_id="h_smoke_persist_$$"
raw="$(printf '{"harness_id":"%s","name":"Smoke Persist","enroll_code":"%s"}' "$persist_id" "$code" | \
  docker run --rm -i --network "$net_ctl" --entrypoint curl "$SERVER_IMAGE" \
  -sS --max-time 10 -w $'\n__SMOKE_META__%{http_code}|%{content_type}' \
  -X POST -H 'Content-Type: application/json' --data-binary @- \
  http://server:3100/v1/harness/enroll)" || die "post-rebuild enroll request failed"
unset code
split_response "$raw"
expect_json 200 "post-rebuild enroll"
contains "$RESP_BODY" '"device_credential":"xgd_' "post-rebuild enroll must return a device credential"
unset raw RESP_BODY

say "checking Server SIGINT graceful stop and restart"
control stop -t 10 server >/dev/null
[ "$(docker inspect --format '{{.State.ExitCode}}' "$server_cid")" = "0" ] || die "server did not exit cleanly on SIGINT"
control start server >/dev/null
wait_healthy "$server_cid" "restarted server"
raw="$(fetch_docker "$net_ctl" "http://server:3100/health")" || die "health after server restart failed"
split_response "$raw"
expect_json 200 "health after server restart"

# ---------------------------------------------------------------------------
# 4. Offline Harness, no published ports, 401 JSON and SIGINT restart.
# ---------------------------------------------------------------------------
say "checking offline Harness 401, no host ports, SIGINT stop and restart"
docker volume create "$VOL_OFFLINE" >/dev/null
docker run -d --name "$OFFLINE_NAME" --network none -v "$VOL_OFFLINE:/data" "$HARNESS_IMAGE" >/dev/null
wait_meta_401 "$OFFLINE_NAME"
expect_json 401 "offline /api/meta without credentials"
contains "$RESP_BODY" '"code"' "offline 401 must be a JSON error envelope"
not_contains "$RESP_BODY" '200' "offline /api/meta must not be 200"
[ -z "$(docker port "$OFFLINE_NAME" 2>/dev/null || true)" ] || die "offline harness must not publish host ports"
ports_json="$(docker inspect --format '{{json .NetworkSettings.Ports}}' "$OFFLINE_NAME")"
[ "$ports_json" = "{}" ] || [ "$ports_json" = "null" ] || die "offline harness has network port bindings: $ports_json"
docker stop -t 10 "$OFFLINE_NAME" >/dev/null
[ "$(docker inspect --format '{{.State.ExitCode}}' "$OFFLINE_NAME")" = "0" ] || die "offline harness did not exit cleanly on SIGINT"
docker start "$OFFLINE_NAME" >/dev/null
wait_meta_401 "$OFFLINE_NAME"
expect_json 401 "restarted offline /api/meta without credentials"
docker stop -t 10 "$OFFLINE_NAME" >/dev/null
[ "$(docker inspect --format '{{.State.ExitCode}}' "$OFFLINE_NAME")" = "0" ] || die "offline harness restart did not stop cleanly"

# ---------------------------------------------------------------------------
# 5. Enrollment/status/start with a one-time code and a consistent URL.
# ---------------------------------------------------------------------------
say "checking enroll, status and subsequent Host start with the same URL"
docker volume create "$VOL_NODE" >/dev/null
node_url="http://localhost"
run_node_cli() {
  docker run --rm --network "container:${caddy_cid}" -v "$VOL_NODE:/data" \
    -e XGRASS_HOME=/data -e XGRASS_SERVER_URL="$node_url" \
    -e XGRASS_ALLOWED_ORIGINS=https://control.smoke.invalid \
    "$HARNESS_IMAGE" "$@"
}
code_out="$(control exec -T server xgrass-server enroll-code --ttl-minutes 5)"
code="$(printf '%s' "$code_out" | grep -oE 'xe_[A-Za-z0-9_-]+' | head -n 1 || true)"
unset code_out
[ -n "$code" ] || die "failed to obtain node enroll code"
if ! enroll_out="$(run_node_cli enroll --server-url "$node_url" --code "$code" 2>&1)"; then
  unset code
  die "harness enroll command failed"
fi
unset code
contains "$enroll_out" '"enrolled": true' "enroll output must report enrolled"
contains "$enroll_out" "\"server_url\": \"${node_url}\"" "enroll output must keep the test URL"
unset enroll_out
status_out="$(run_node_cli status)"
contains "$status_out" '"enrolled": true' "status must report enrolled on the same volume"
contains "$status_out" "\"server_url\": \"${node_url}\"" "status must report the same server URL"
contains "$status_out" '"harness_id"' "status must include harness_id"
not_contains "$status_out" 'xgd_' "status must not print the device credential"
unset status_out

docker run -d --name "$NODE_NAME" --network "container:${caddy_cid}" -v "$VOL_NODE:/data" \
  -e XGRASS_HOME=/data -e XGRASS_SERVER_URL="$node_url" \
  -e XGRASS_ALLOWED_ORIGINS=https://control.smoke.invalid \
  "$HARNESS_IMAGE" >/dev/null
[ -z "$(docker port "$NODE_NAME" 2>/dev/null || true)" ] || die "started harness must not publish host ports"
wait_meta_401 "$NODE_NAME"
expect_json 401 "enrolled harness /api/meta without credentials"
sleep 2
[ "$(docker inspect --format '{{.State.Running}}' "$NODE_NAME")" = "true" ] || die "enrolled harness exited after startup"
docker stop -t 10 "$NODE_NAME" >/dev/null
[ "$(docker inspect --format '{{.State.ExitCode}}' "$NODE_NAME")" = "0" ] || die "enrolled harness did not stop cleanly on SIGINT"

say "PASS: all Docker smoke assertions succeeded"
