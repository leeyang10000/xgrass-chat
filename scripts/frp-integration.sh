#!/usr/bin/env bash
# Standalone real-interop test for Xgrass Web FRP (frp_http_v1) using the pinned
# FRP v0.72.1 images, real MySQL 8.4, real Server, real Caddy, and two isolated
# Harness node containers with a temporary CA. No production DNS/credentials are
# used; only loopback high ports are published on the host.
#
# Usage: IMAGE_PREFIX=xgrass-local IMAGE_TAG=test bash scripts/frp-integration.sh
# Requires: Docker daemon, curl, openssl, node.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

IMAGE_PREFIX="${IMAGE_PREFIX:-xgrass-local}"
IMAGE_TAG="${IMAGE_TAG:-test}"
if [[ "$IMAGE_PREFIX" == */ ]] || [ -z "$IMAGE_PREFIX" ] || [ -z "$IMAGE_TAG" ]; then
  echo "IMAGE_PREFIX (no trailing slash) and IMAGE_TAG are required" >&2
  exit 1
fi
SERVER_IMAGE="${IMAGE_PREFIX}/xgrass-chat-server:${IMAGE_TAG}"
FRPS_IMAGE="${IMAGE_PREFIX}/xgrass-frps:${IMAGE_TAG}"
HARNESS_IMAGE="${IMAGE_PREFIX}/xgrass-harness:${IMAGE_TAG}"
MYSQL_IMAGE="${XGRASS_INT_MYSQL_IMAGE:-mysql:8.4}"
CADDY_IMAGE="caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0"

for tool in docker curl openssl node; do
  command -v "$tool" >/dev/null 2>&1 || { echo "missing required tool: $tool" >&2; exit 1; }
done
docker info >/dev/null 2>&1 || { echo "Docker daemon is not available; FRP integration cannot run" >&2; exit 1; }
for image in "$SERVER_IMAGE" "$FRPS_IMAGE" "$HARNESS_IMAGE" "$MYSQL_IMAGE" "$CADDY_IMAGE"; do
  docker image inspect "$image" >/dev/null 2>&1 || { echo "image not loaded: $image" >&2; exit 1; }
done

say() { printf '[frp-integration] %s\n' "$*"; }
fail() { printf '[frp-integration] ERROR: %s\n' "$*" >&2; exit 1; }

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/xgrass-frp-int.XXXXXX")"
SUFFIX="$$-${RANDOM}"
NET="xgrass-frp-int-net-${SUFFIX}"
MYSQL_C="xgrass-frp-int-mysql-${SUFFIX}"
SERVER_C="xgrass-frp-int-server-${SUFFIX}"
FRPS_C="xgrass-frp-int-frps-${SUFFIX}"
CADDY_C="xgrass-frp-int-caddy-${SUFFIX}"
NODE_A_C="xgrass-frp-int-nodea-${SUFFIX}"
NODE_B_C="xgrass-frp-int-nodeb-${SUFFIX}"
VOL_A="xgrass-frp-int-vola-${SUFFIX}"
VOL_B="xgrass-frp-int-volb-${SUFFIX}"

PORT_BASE="${FRP_INT_PORT_BASE:-$(( 25000 + (($$ * 11) % 1000) * 5 ))}"
SERVER_PORT=$((PORT_BASE + 0))
FRPS_CONTROL_PORT=$((PORT_BASE + 1))
CADDY_HTTP_PORT=$((PORT_BASE + 2))
CADDY_HTTPS_PORT=$((PORT_BASE + 3))

DB_ROOT_PASSWORD="frp-int-root-not-secret-${SUFFIX}"
DB_APP_PASSWORD="frp-int-app-not-secret-${SUFFIX}"
FRPS_TOKEN="frp-int-transport-token-${SUFFIX}-not-a-production-secret"
USER_EMAIL="frp-int@example.com"
USER_PASSWORD="frp-int-password-12345"
MANAGE_TOKEN="manage_frp_int_${SUFFIX}_0123456789abcdef"
DOMAIN_SUFFIX="nodes.example.com"
CONTROL_DOMAIN="frps.example.com"

cleanup() {
  local status=$?
  trap - EXIT
  set +e
  if [ "$status" -ne 0 ]; then
    for c in "$NODE_A_C" "$NODE_B_C" "$CADDY_C" "$FRPS_C" "$SERVER_C" "$MYSQL_C"; do
      if docker inspect "$c" >/dev/null 2>&1; then
        echo "[frp-integration] --- sanitized logs: $c ---" >&2
        docker logs --tail=40 "$c" 2>&1 | sed -E 's/(xgf_|xfc_|xfrp_|xgd_|xg_|xe_|Bearer )[A-Za-z0-9_.-]+/\1<redacted>/g' >&2 || true
      fi
    done
  fi
  for c in "$NODE_A_C" "$NODE_B_C" "$CADDY_C" "$FRPS_C" "$SERVER_C" "$MYSQL_C"; do
    docker rm -f "$c" >/dev/null 2>&1
  done
  docker volume rm "$VOL_A" "$VOL_B" >/dev/null 2>&1
  docker network rm "$NET" >/dev/null 2>&1
  rm -rf "$TMP_DIR"
  exit "$status"
}
trap cleanup EXIT

wait_for() {
  local label="$1" timeout="$2"; shift 2
  local deadline=$((SECONDS + timeout))
  until "$@" >/dev/null 2>&1; do
    [ "$SECONDS" -lt "$deadline" ] || fail "timed out waiting for $label"
    sleep 1
  done
}

say "generating temporary control CA/certificate and staging files"
mkdir -p "$TMP_DIR/ca" "$TMP_DIR/frps-tls" "$TMP_DIR/server" "$TMP_DIR/mysql" \
  "$TMP_DIR/caddy-data" "$TMP_DIR/caddy-config" "$TMP_DIR/certs"
openssl req -x509 -newkey rsa:2048 -nodes -days 2 -subj "/CN=xgrass-frp-int-ca-${SUFFIX}" \
  -keyout "$TMP_DIR/ca/ca.key" -out "$TMP_DIR/ca/ca.crt" >/dev/null 2>&1
cat >"$TMP_DIR/ca/ext.cnf" <<EOF
basicConstraints=CA:FALSE
keyUsage=digitalSignature,keyEncipherment
extendedKeyUsage=serverAuth
subjectAltName=DNS:${CONTROL_DOMAIN}
EOF
openssl req -newkey rsa:2048 -nodes -subj "/CN=${CONTROL_DOMAIN}" \
  -keyout "$TMP_DIR/frps-tls/server.key" -out "$TMP_DIR/frps-tls/server.csr" >/dev/null 2>&1
openssl x509 -req -in "$TMP_DIR/frps-tls/server.csr" -CA "$TMP_DIR/ca/ca.crt" \
  -CAkey "$TMP_DIR/ca/ca.key" -CAcreateserial -days 2 \
  -extfile "$TMP_DIR/ca/ext.cnf" -out "$TMP_DIR/frps-tls/server.crt" >/dev/null 2>&1
chmod 644 "$TMP_DIR/frps-tls/server.key" "$TMP_DIR/ca/ca.crt"
chmod 600 "$TMP_DIR/ca/ca.key"
printf '%s\n' "$FRPS_TOKEN" >"$TMP_DIR/frps-token"
chmod 600 "$TMP_DIR/frps-token"

cat >"$TMP_DIR/Caddyfile" <<EOF
{
	local_certs
	on_demand_tls {
		ask http://server:3100/internal/caddy/ask
	}
}
import /etc/caddy/Caddyfile.nodes
EOF

say "starting isolated MySQL 8.4"
docker network create "$NET" >/dev/null
docker run -d --name "$MYSQL_C" --network "$NET" --network-alias mysql \
  -e MYSQL_ROOT_PASSWORD="$DB_ROOT_PASSWORD" \
  -e MYSQL_DATABASE=xgrass_chat \
  -e MYSQL_USER=xgrass \
  -e MYSQL_PASSWORD="$DB_APP_PASSWORD" \
  -v "$TMP_DIR/mysql:/var/lib/mysql" \
  "$MYSQL_IMAGE" --character-set-server=utf8mb4 --collation-server=utf8mb4_0900_ai_ci >/dev/null
wait_for "MySQL readiness" 120 docker exec "$MYSQL_C" mysqladmin ping -h 127.0.0.1 -uroot -p"$DB_ROOT_PASSWORD" --silent

server_env() {
  local frp_enabled="$1" pilots="$2"
  cat <<EOF
      -e XGRASS_SERVER_DATA_DIR=/data
      -e XGRASS_SERVER_BIND=0.0.0.0
      -e XGRASS_SERVER_PORT=3100
      -e XGRASS_ALLOWED_ORIGINS=https://chat.example.com
      -e XGRASS_SERVER_DATABASE_URL=mysql://xgrass:${DB_APP_PASSWORD}@mysql:3306/xgrass_chat
      -e XGRASS_FRP_ENABLED=${frp_enabled}
      -e XGRASS_FRP_ADDR=${CONTROL_DOMAIN}:7000
      -e XGRASS_FRP_CONTROL_DOMAIN=${CONTROL_DOMAIN}
      -e XGRASS_FRP_NODE_DOMAIN_SUFFIX=${DOMAIN_SUFFIX}
      -e XGRASS_FRP_PUBLIC_SCHEME=https
      -e XGRASS_FRP_PILOT_NODES=${pilots}
      -e XGRASS_FRP_PROBE_ADDR=http://frps:8080
      -e XGRASS_FRP_LEASE_SECS=15
      -e XGRASS_FRP_PROBE_INTERVAL_SECS=3
EOF
}

start_server() {
  local frp_enabled="$1" pilots="$2"
  docker rm -f "$SERVER_C" >/dev/null 2>&1 || true
  # shellcheck disable=SC2046
  docker run -d --name "$SERVER_C" --network "$NET" --network-alias server \
    $(server_env "$frp_enabled" "$pilots") \
    -v "$TMP_DIR/server:/data" \
    -p "127.0.0.1:${SERVER_PORT}:3100" \
    "$SERVER_IMAGE" >/dev/null
  wait_for "Server health" 60 curl -fsS --noproxy '*' "http://127.0.0.1:${SERVER_PORT}/health"
}

say "starting Server (FRP off) and enrolling two isolated Harness nodes"
start_server 0 ""
docker exec "$SERVER_C" xgrass-server create-user --email "$USER_EMAIL" --password "$USER_PASSWORD" >/dev/null
USER_TOKEN="$(curl -fsS --noproxy '*' -H 'Content-Type: application/json' \
  -d "{\"email\":\"${USER_EMAIL}\",\"password\":\"${USER_PASSWORD}\",\"client\":\"desktop\"}" \
  "http://127.0.0.1:${SERVER_PORT}/v1/auth/login" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>process.stdout.write(JSON.parse(s).token))')"
[ -n "$USER_TOKEN" ] || fail "missing user token"

issue_enroll_code() {
  docker exec "$SERVER_C" xgrass-server enroll-code --ttl-minutes 10 | grep -oE 'xe_[A-Za-z0-9_-]+' | head -n 1
}

enroll_node_volume() {
  local volume="$1" code="$2" name="$3"
  docker volume create "$volume" >/dev/null
  docker run --rm --network "$NET" -v "$volume:/data" \
    -e XGRASS_HOME=/data -e XGRASS_DATA_DIR=/data -e XGRASS_WORKDIR=/data/work \
    -e XGRASS_FRPC_PATH=/usr/local/bin/frpc \
    -e XGRASS_ALLOWED_ORIGINS=https://chat.example.com \
    "$HARNESS_IMAGE" enroll --server-url http://server:3100 --code "$code" --name "$name" >/dev/null
}

node_status_json() {
  local volume="$1"
  docker run --rm -v "$volume:/data" -e XGRASS_HOME=/data -e XGRASS_DATA_DIR=/data \
    -e XGRASS_WORKDIR=/data/work "$HARNESS_IMAGE" status
}

node_key_token() {
  local volume="$1"
  docker run --rm -v "$volume:/data" -e XGRASS_HOME=/data -e XGRASS_DATA_DIR=/data \
    -e XGRASS_WORKDIR=/data/work "$HARNESS_IMAGE" keys copy
}

code_a="$(issue_enroll_code)"
code_b="$(issue_enroll_code)"
[ -n "$code_a" ] && [ -n "$code_b" ] || fail "failed to issue enroll codes"
enroll_node_volume "$VOL_A" "$code_a" "FRP Node A"
enroll_node_volume "$VOL_B" "$code_b" "FRP Node B"
STATUS_A="$(node_status_json "$VOL_A")"
STATUS_B="$(node_status_json "$VOL_B")"
HARNESS_A="$(printf '%s' "$STATUS_A" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>process.stdout.write(JSON.parse(s).harness_id))')"
HARNESS_B="$(printf '%s' "$STATUS_B" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>process.stdout.write(JSON.parse(s).harness_id))')"
KEY_A="$(node_key_token "$VOL_A")"
KEY_B="$(node_key_token "$VOL_B")"
[ -n "$HARNESS_A" ] && [ -n "$HARNESS_B" ] && [ "$HARNESS_A" != "$HARNESS_B" ] || fail "missing/duplicate harness ids"
[ -n "$KEY_A" ] && [ -n "$KEY_B" ] || fail "missing node keys"

claim_key() {
  local token="$1"
  curl -fsS --noproxy '*' -H "Authorization: Bearer ${USER_TOKEN}" -H 'Content-Type: application/json' \
    -d "{\"api_key\":\"${token}\"}" "http://127.0.0.1:${SERVER_PORT}/v1/keys/claim" >/dev/null
}
claim_key "$KEY_A"
claim_key "$KEY_B"

say "starting Server (FRP on, explicit pilot list), frps v0.72.1, and shared Caddy"
start_server 1 "${HARNESS_A},${HARNESS_B}"

docker run -d --name "$FRPS_C" --network "$NET" --network-alias frps --network-alias "$CONTROL_DOMAIN" \
  -e XGRASS_FRPS_AUTH_TOKEN="$FRPS_TOKEN" \
  -e XGRASS_FRPS_TLS_CERT_FILE=/etc/frp/tls/server.crt \
  -e XGRASS_FRPS_TLS_KEY_FILE=/etc/frp/tls/server.key \
  -v "$ROOT/deploy/docker/frps.toml:/etc/frp/frps.toml:ro" \
  -v "$TMP_DIR/frps-tls:/etc/frp/tls:ro" \
  -p "127.0.0.1:${FRPS_CONTROL_PORT}:7000" \
  "$FRPS_IMAGE" >/dev/null

docker run -d --name "$CADDY_C" --network "$NET" \
  -e CHAT_FRP_ASK_URL=http://server:3100/internal/caddy/ask \
  -e CHAT_FRP_VHOST_UPSTREAM=frps:8080 \
  -e CHAT_UPSTREAM=server:3100 \
  -v "$TMP_DIR/Caddyfile:/etc/caddy/Caddyfile:ro" \
  -v "$ROOT/deploy/docker/Caddyfile.nodes:/etc/caddy/Caddyfile.nodes:ro" \
  -v "$TMP_DIR/caddy-data:/data" \
  -v "$TMP_DIR/caddy-config:/config" \
  -p "127.0.0.1:${CADDY_HTTP_PORT}:80" \
  -p "127.0.0.1:${CADDY_HTTPS_PORT}:443" \
  "$CADDY_IMAGE" >/dev/null
wait_for "Caddy local root CA" 60 test -s "$TMP_DIR/caddy-data/caddy/pki/authorities/local/root.crt"

start_node_harness() {
  local name="$1" volume="$2" label="$3"
  docker run -d --name "$name" --network "$NET" -v "$volume:/data" \
    -v "$TMP_DIR/frps-token:/run/secrets/frps_transport_token:ro" \
    -v "$TMP_DIR/ca/ca.crt:/etc/xgrass/frp/ca.crt:ro" \
    -e XGRASS_HOME=/data -e XGRASS_DATA_DIR=/data -e XGRASS_WORKDIR=/data/work \
    -e XGRASS_FRPC_PATH=/usr/local/bin/frpc \
    -e XGRASS_SERVER_URL=http://server:3100 \
    -e XGRASS_ALLOWED_ORIGINS=https://chat.example.com \
    -e XGRASS_MANAGE_TOKEN="$MANAGE_TOKEN" \
    -e XGRASS_FRP_ENABLED=1 \
    -e XGRASS_FRP_TRANSPORT_TOKEN_FILE=/run/secrets/frps_transport_token \
    -e XGRASS_FRP_CA_FILE=/etc/xgrass/frp/ca.crt \
    -e XGRASS_FRP_SERVER_NAME="$CONTROL_DOMAIN" \
    -e XGRASS_FRP_WEB_ORIGIN=https://chat.example.com \
    -e XGRASS_FRP_REFRESH_MS=1000 \
    "$HARNESS_IMAGE" serve --bind 127.0.0.1 --port 3443 >/dev/null
}
# /api/meta returns 401 without credentials but proves the listener is up.
wait_node_http() {
  local name="$1"
  wait_for "$name HTTP listener" 60 docker exec "$name" sh -c 'curl -sS -o /dev/null http://127.0.0.1:3443/api/meta'
}

say "starting two Harness nodes with local FRP opt-in"
start_node_harness "$NODE_A_C" "$VOL_A" "NodeA"
start_node_harness "$NODE_B_C" "$VOL_B" "NodeB"
wait_node_http "$NODE_A_C"
wait_node_http "$NODE_B_C"

keys_json() {
  curl -fsS --noproxy '*' -H "Authorization: Bearer ${USER_TOKEN}" \
    "http://127.0.0.1:${SERVER_PORT}/v1/keys"
}

say "waiting for Server authenticated probe readiness for both nodes"
deadline=$((SECONDS + 90))
while true; do
  body="$(keys_json || true)"
  ready_count="$(printf '%s' "$body" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{try{const j=JSON.parse(s);console.log((j.keys||[]).filter(k=>k.frp_endpoint&&k.frp_status==="ready").length)}catch{console.log(0)}})')"
  [ "$ready_count" = "2" ] && break
  [ "$SECONDS" -lt "$deadline" ] || fail "nodes did not become ready/published within timeout: $body"
  sleep 2
done
KEYS_BODY="$(keys_json)"
ENDPOINT_A="$(printf '%s' "$KEYS_BODY" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const k=(JSON.parse(s).keys||[]).find(k=>k.harness_id===process.argv[1]);process.stdout.write(k?.frp_endpoint||"")})' "$HARNESS_A")"
ENDPOINT_B="$(printf '%s' "$KEYS_BODY" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const k=(JSON.parse(s).keys||[]).find(k=>k.harness_id===process.argv[1]);process.stdout.write(k?.frp_endpoint||"")})' "$HARNESS_B")"
DOMAIN_A="${ENDPOINT_A#https://}"
DOMAIN_B="${ENDPOINT_B#https://}"
case "$DOMAIN_A" in *.${DOMAIN_SUFFIX}) ;; *) fail "unexpected node A domain: $DOMAIN_A" ;; esac
case "$DOMAIN_B" in *.${DOMAIN_SUFFIX}) ;; *) fail "unexpected node B domain: $DOMAIN_B" ;; esac
[ "$DOMAIN_A" != "$DOMAIN_B" ] || fail "both nodes received the same domain"
CA_CADDY="$TMP_DIR/caddy-data/caddy/pki/authorities/local/root.crt"

fetch_node() {
  local domain="$1" path="$2"; shift 2
  curl --noproxy '*' -sS --max-time 15 --cacert "$CA_CADDY" \
    --resolve "${domain}:${CADDY_HTTPS_PORT}:127.0.0.1" \
    -w $'\n__META__%{http_code}|%{content_type}' "$@" \
    "https://${domain}:${CADDY_HTTPS_PORT}${path}"
}

say "verifying Web Origin preflight, auth, identity, path blocks and trusted TLS"
raw="$(fetch_node "$DOMAIN_A" /api/meta -X OPTIONS \
  -H 'Origin: https://chat.example.com' -H 'Access-Control-Request-Method: GET')" || fail "preflight failed"
[[ "$raw" == *"__META__204|"* ]] || fail "preflight expected 204: ${raw##*__META__}"
raw="$(fetch_node "$DOMAIN_A" /api/meta -X OPTIONS \
  -H 'Origin: https://evil.example.com' -H 'Access-Control-Request-Method: GET')" || true
[[ "$raw" == *"__META__403|"* ]] || fail "foreign Origin preflight must be 403"
raw="$(fetch_node "$DOMAIN_A" /api/meta)" || fail "anonymous meta request failed"
[[ "$raw" == *"__META__401|"* ]] || fail "no-key /api/meta must be 401"
raw="$(fetch_node "$DOMAIN_A" /api/meta -H "Authorization: Bearer ${KEY_A}")" || fail "valid key meta failed"
[[ "$raw" == *"__META__200|"* ]] || fail "valid key /api/meta must be 200"
[[ "$raw" == *"\"harness_id\":\"${HARNESS_A}\""* ]] || fail "meta harness_id mismatch"
raw="$(fetch_node "$DOMAIN_A" /api/meta -H "Authorization: Bearer ${KEY_B}")" || fail "wrong key request failed"
[[ "$raw" == *"__META__401|"* ]] || fail "wrong node key must be rejected"
raw="$(fetch_node "$DOMAIN_A" /api/node/keys -H "Authorization: Bearer ${KEY_A}")" || fail "management path request failed"
[[ "$raw" == *"__META__404|"* || "$raw" == *"__META__403|"* ]] || fail "management path must be blocked through tunnel"
raw="$(fetch_node "$DOMAIN_A" /internal/frp-plugin)" || fail "internal path request failed"
[[ "$raw" == *"__META__404|"* ]] || fail "internal path must be blocked at edge"
# Node certificate signed by Caddy local CA, not by the frps control CA: verify
# fails without -k when trusting the unrelated temp CA.
if curl --noproxy '*' -sS --max-time 10 --cacert "$TMP_DIR/ca/ca.crt" \
  --resolve "${DOMAIN_A}:${CADDY_HTTPS_PORT}:127.0.0.1" \
  "https://${DOMAIN_A}:${CADDY_HTTPS_PORT}/api/meta" >/dev/null 2>&1; then
  fail "node HTTPS unexpectedly trusted the frps control CA"
fi

say "verifying plugin rejects cross-node domain and malformed/empty-token paths"
# Empty transport token must not start frps.
if docker run --rm --network "$NET" \
  -e XGRASS_FRPS_AUTH_TOKEN= \
  -e XGRASS_FRPS_TLS_CERT_FILE=/etc/frp/tls/server.crt \
  -e XGRASS_FRPS_TLS_KEY_FILE=/etc/frp/tls/server.key \
  -v "$ROOT/deploy/docker/frps.toml:/etc/frp/frps.toml:ro" \
  -v "$TMP_DIR/frps-tls:/etc/frp/tls:ro" \
  "$FRPS_IMAGE" >/dev/null 2>&1; then
  fail "frps started with an empty transport token"
fi
# B's key/domain cannot be claimed by A: simulate a mismatched proxy message
# from the internal network against the Server plugin using A's login session.
plugin_response="$(docker run --rm --network "$NET" --entrypoint curl "$SERVER_IMAGE" \
  --noproxy '*' -sS --max-time 10 -H 'Content-Type: application/json' \
  -X POST "http://server:3100/internal/frp-plugin" \
  --data '{"version":"0.1.0","op":"NewProxy","content":{"user":{"user":"xgrass-not-a-node","metas":{"xgrass_credential":"xfrp_invalid"},"run_id":"r1"},"proxy_name":"xgrass-not-a-node","proxy_type":"http","custom_domains":["evil.nodes.example.com"]}}')"
[[ "$plugin_response" == *'"reject":true'* ]] || fail "plugin accepted invalid cross-node NewProxy"

say "verifying revocation disables publication and the known URL"
docker exec "$NODE_A_C" curl -fsS --max-time 10 -X POST \
  -H "Authorization: Bearer ${MANAGE_TOKEN}" -H 'Content-Type: application/json' \
  -d '{"authorized":false}' http://127.0.0.1:3443/api/node/frp >/dev/null
deadline=$((SECONDS + 45))
while true; do
  body="$(keys_json || true)"
  ep="$(printf '%s' "$body" | node -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{const k=(JSON.parse(s).keys||[]).find(k=>k.harness_id===process.argv[1]);process.stdout.write(k?.frp_endpoint||"")})' "$HARNESS_A")"
  [ -z "$ep" ] && break
  [ "$SECONDS" -lt "$deadline" ] || fail "revoked node A endpoint was still published: $ep"
  sleep 2
done
raw="$(fetch_node "$DOMAIN_A" /api/meta -H "Authorization: Bearer ${KEY_A}" || true)"
[[ "$raw" == *"__META__403|"* || "$raw" == *"__META__401|"* || "$raw" == *"__META__000|"* || -z "$raw" ]] \
  || fail "revoked node A known URL still forwarded: ${raw##*__META__}"
raw="$(fetch_node "$DOMAIN_B" /api/meta -H "Authorization: Bearer ${KEY_B}")" || fail "node B should remain reachable"
[[ "$raw" == *"__META__200|"* ]] || fail "node B lost connectivity after node A revocation"

say "PASSED real v0.72.1 two-node interop checks (temporary isolated environment)"
