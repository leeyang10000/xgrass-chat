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
# Server + frps are the shipped images. Node Harness container checks are
# opt-in only (set SMOKE_INCLUDE_HARNESS=1 and load xgrass-harness locally).
INCLUDE_HARNESS="${SMOKE_INCLUDE_HARNESS:-0}"
CADDY_IMAGE="caddy:2-alpine@sha256:003a97808e781aa9f7e75cc2f43d34d461099031faf5e20faefb9f61126836f0"
SMOKE_TOKEN="smoke-only-frps-token-not-a-secret"
SMOKE_DB_ROOT_PASSWORD="smoke-root-only-not-secret-9f3a7c1e"
SMOKE_DB_PASSWORD="smoke-app-only-not-secret-7c2b4d8e"

ACR_PREFIX="registry.example.com/xgrass"
ACR_TAG="1a2b3c4"
SMOKE_WEB_HOST="chat.example.com"
SMOKE_ADMIN_HOST="chat-admin.example.com"
SMOKE_API_HOST="chat-server.example.com"

say() { printf '[docker-smoke] %s\n' "$*"; }
die() { printf '[docker-smoke] ERROR: %s\n' "$*" >&2; exit 1; }

for tool in docker curl node; do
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

required_images=("$SERVER_IMAGE" "$FRPS_IMAGE")
if [ "$INCLUDE_HARNESS" = "1" ]; then
  required_images+=("$HARNESS_IMAGE")
fi
for image in "${required_images[@]}"; do
  docker image inspect "$image" >/dev/null 2>&1 || die "image is not loaded: $image"
done

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/xgrass-docker-smoke.XXXXXX")"
ENV_CTL_PROD="$TMP_DIR/env.control.prod"
ENV_CTL_PROD_OVERRIDE="$TMP_DIR/env.control.prod.override"
ENV_CTL_PROD_FRP="$TMP_DIR/env.control.prod.frp"
ENV_NODE_PROD="$TMP_DIR/env.node.prod"
ENV_MISSING_TAG="$TMP_DIR/env.missing-tag"
ENV_MISSING_ROOT_PW="$TMP_DIR/env.missing-root-password"
ENV_MISSING_APP_PW="$TMP_DIR/env.missing-app-password"
ENV_CTL="$TMP_DIR/env.control"
ENV_CTL_MYSQL="$TMP_DIR/env.control.mysql-rebuild"
DATA_CTL="$TMP_DIR/ctl-data"
DATA_MYSQL_REBUILD="$TMP_DIR/mysql-rebuild-data"
ENV_NODE="$TMP_DIR/env.node"
PROD_CTL_JSON="$TMP_DIR/prod-control.json"
PROD_CTL_ACR_JSON="$TMP_DIR/prod-control-acr.json"
PROD_CTL_OVERRIDE_JSON="$TMP_DIR/prod-control-override.json"
PROD_CTL_FRP_JSON="$TMP_DIR/prod-control-frp.json"
PROD_NODE_JSON="$TMP_DIR/prod-node.json"
CI_CTL_JSON="$TMP_DIR/ci-control.json"
CI_NODE_JSON="$TMP_DIR/ci-node.json"
FRP_TLS_DIR="$TMP_DIR/frp-tls"
mkdir -p "$FRP_TLS_DIR"
command -v openssl >/dev/null 2>&1 || die "missing required tool: openssl (for temporary frps control TLS cert)"
openssl req -x509 -newkey rsa:2048 -nodes -days 2 \
  -keyout "$FRP_TLS_DIR/server.key" -out "$FRP_TLS_DIR/server.crt" \
  -subj "/CN=frps.example.com" -addext "subjectAltName=DNS:frps.example.com" >/dev/null 2>&1 \
  || die "failed to generate temporary frps control TLS certificate"
chmod 600 "$FRP_TLS_DIR/server.key"

CTL_PROJECT="xgrass-smoke-ctl-$$-$RANDOM"
MYSQL_REBUILD_PROJECT="xgrass-smoke-mysql-$$-$RANDOM"
NODE_PROJECT="xgrass-smoke-node-$$-$RANDOM"
VOL_CHECK="xgrass-smoke-vol-check-$$-$RANDOM"
VOL_OFFLINE="xgrass-smoke-vol-offline-$$-$RANDOM"
VOL_NODE="xgrass-smoke-vol-node-$$-$RANDOM"
OFFLINE_NAME="xgrass-smoke-offline-$$-$RANDOM"
NODE_NAME="xgrass-smoke-node-$$-$RANDOM"

PORT_BASE="${SMOKE_PORT_BASE:-$(( 20000 + (($$ * 7) % 2000) * 5 ))}"
CI_CONTROL_HTTP_PORT=$((PORT_BASE + 0))
CI_FRP_BIND_PORT=$((PORT_BASE + 1))
CI_FRP_HTTP_PORT=$((PORT_BASE + 2))

REDACT_EXPR='s/(xgd_|xfrp_|xgs_|xg_|xe_|xp_|xgb_)[A-Za-z0-9_-]+/\1<redacted>/g; s/(Bearer )[A-Za-z0-9_.-]+/\1<redacted>/g; s#mysql://[^[:space:]]+#mysql://<redacted>#g; s/(MYSQL_ROOT_PASSWORD|MYSQL_PASSWORD)=[^[:space:]]+/\1=<redacted>/g'

# Run Compose without inheriting CI/parent shell overrides so --env-file is the
# only source of image/compose variables.
compose_clean() {
  (
    unset IMAGE_PREFIX IMAGE_TAG SERVER_IMAGE_NAME COMPOSE_PROFILES COMPOSE_FILE COMPOSE_PROJECT_NAME \
      FRP_IP CONTROL_IP XGRASS_SITE_ADDRESS \
      XGRASS_ALLOWED_ORIGINS XGRASS_FRP_ENABLED XGRASS_FRP_ADDR XGRASS_FRP_NODE_DOMAIN_SUFFIX \
      XGRASS_FRP_PUBLIC_SCHEME XGRASS_FRPS_AUTH_TOKEN XGRASS_SERVER_URL XGRASS_TLS_CERT XGRASS_TLS_KEY \
      XGRASS_FRP_CONTROL_DOMAIN XGRASS_FRP_PILOT_NODES XGRASS_FRP_PROBE_ADDR XGRASS_FRP_LEASE_SECS \
      XGRASS_FRP_PROBE_INTERVAL_SECS XGRASS_FRP_TLS_DIR XGRASS_FRPS_TLS_CERT_FILE XGRASS_FRPS_TLS_KEY_FILE \
      FRP_VHOST_HTTP_PORT XGRASS_FRP_TRANSPORT_TOKEN_FILE XGRASS_FRP_CA_FILE XGRASS_FRP_SERVER_NAME \
      XGRASS_FRP_WEB_ORIGIN \
      MYSQL_ROOT_PASSWORD MYSQL_PASSWORD MYSQL_DATABASE MYSQL_USER XGRASS_SERVER_DATABASE_URL \
      XGRASS_CONTROL_DATA_DIR \
      CI_CONTROL_HTTP_PORT CI_FRP_BIND_PORT CI_FRP_HTTP_PORT \
      CADDY_EMAIL CADDY_IMAGE CHAT_WEB_SITE CHAT_ADMIN_SITE CHAT_API_SITE CHAT_UPSTREAM XGRASS_UPSTREAM \
      CHAT_FRP_ASK_URL CHAT_FRP_VHOST_UPSTREAM \
      XGRASS_ADMIN_HOSTS XGRASS_ADMIN_DIR
    docker compose "$@"
  )
}
control() {
  compose_clean -p "$CTL_PROJECT" --env-file "$ENV_CTL" \
    -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml "$@"
}
mysql_rebuild() {
  compose_clean -p "$MYSQL_REBUILD_PROJECT" --env-file "$ENV_CTL_MYSQL" \
    -f deploy/docker/compose.control.yaml -f deploy/docker/compose.ci.yaml "$@"
}
node_stack() {
  compose_clean -p "$NODE_PROJECT" --env-file "$ENV_NODE" \
    -f deploy/docker/compose.node.yaml "$@"
}
expect_config_fail() {
  local label="$1"; shift
  if "$@" >/dev/null 2>&1; then
    die "expected compose config to fail: $label"
  fi
}

NODE_ASSERT="$(cat <<'NODE'
const fs = require('fs');
const config = JSON.parse(fs.readFileSync(0, 'utf8'));
const [mode, ...args] = process.argv.slice(1);

function fail(message) {
  console.error(`[docker-smoke] compose config assertion failed (${mode}): ${message}`);
  process.exit(1);
}
function eq(actual, expected, label) {
  if (actual !== expected) {
    fail(`${label}: expected ${JSON.stringify(expected)}, got ${JSON.stringify(actual)}`);
  }
}
function ok(condition, label) {
  if (!condition) fail(label);
}
function service(name) {
  const found = config.services && config.services[name];
  if (!found) fail(`missing service ${name}`);
  return found;
}
function collectPorts() {
  const result = [];
  for (const [name, svc] of Object.entries(config.services || {})) {
    for (const p of (svc.ports || [])) {
      result.push({
        service: name,
        host_ip: String(p.host_ip ?? ''),
        published: String(p.published ?? ''),
        target: Number(p.target),
        protocol: p.protocol,
      });
    }
  }
  return result;
}
function noBuild(configValue) {
  for (const [name, svc] of Object.entries(configValue.services || {})) {
    ok(!svc.build, `service ${name} must not define build in compose`);
  }
}
function assertMysqlWiring(server, expectedMysqlImage, appPassword, rootPassword) {
  const mysql = service('mysql');
  eq(mysql.image, expectedMysqlImage, 'mysql image');
  ok(!mysql.ports || mysql.ports.length === 0, 'mysql must not publish host ports');
  eq(Object.keys(mysql.networks || {}).join(','), 'control', 'mysql networks must be only control');
  ok(!Object.prototype.hasOwnProperty.call(mysql.networks || {}, 'proxy'), 'mysql must not attach to proxy');
  eq(String(mysql.restart), 'unless-stopped', 'mysql restart policy');
  ok(!config.volumes || (!Object.prototype.hasOwnProperty.call(config.volumes, 'server_data') && !Object.prototype.hasOwnProperty.call(config.volumes, 'mysql_data')), 'control data must use bind mounts, not named volumes');
  const mysqlMounts = (mysql.volumes || []).map(v => typeof v === 'string' ? v : `${v.type || ''}:${v.source}:${v.target}`);
  ok(mysqlMounts.some(v => v.includes('/var/lib/mysql') && (v.includes('data/mysql') || v.includes('bind:'))), 'mysql datadir must bind-mount at /var/lib/mysql');
  const serverMounts = (server.volumes || []).map(v => typeof v === 'string' ? v : `${v.type || ''}:${v.source}:${v.target}`);
  ok(serverMounts.some(v => /:\/data$/.test(v) && (v.includes('data/server') || v.includes('bind:'))), 'server data must bind-mount at /data');
  const mysqlEnv = mysql.environment || {};
  eq(String(mysqlEnv.MYSQL_DATABASE), 'xgrass_chat', 'mysql database name');
  eq(String(mysqlEnv.MYSQL_USER), 'xgrass', 'mysql application user');
  ok(String(mysqlEnv.MYSQL_ROOT_PASSWORD) === rootPassword, 'mysql root password must come from environment');
  ok(String(mysqlEnv.MYSQL_PASSWORD) === appPassword, 'mysql application password must come from environment');
  const healthTest = (mysql.healthcheck && mysql.healthcheck.test) || [];
  const healthText = Array.isArray(healthTest) ? healthTest.join(' ') : String(healthTest);
  ok(healthText.includes('127.0.0.1') && healthText.includes('SELECT 1') && healthText.includes('xgrass_chat'), 'mysql healthcheck must query application database over local TCP');
  ok(healthText.includes('MYSQL_USER') && healthText.includes('MYSQL_PASSWORD'), 'mysql healthcheck must use container application credentials');
  ok(server.depends_on && server.depends_on.mysql && server.depends_on.mysql.condition === 'service_healthy', 'server must depend on healthy mysql');
  const env = server.environment || {};
  ok(!Object.prototype.hasOwnProperty.call(env, 'MYSQL_ROOT_PASSWORD'), 'server must not expose MYSQL_ROOT_PASSWORD');
  ok(!Object.prototype.hasOwnProperty.call(env, 'MYSQL_PASSWORD'), 'server must not expose MYSQL_PASSWORD');
  ok(!JSON.stringify(env).includes(rootPassword), 'server environment must not contain root password');
  ok(env.XGRASS_SERVER_DATABASE_URL === `mysql://xgrass:${appPassword}@mysql:3306/xgrass_chat`, 'server database URL must target xgrass_chat via mysql service');
  eq(env.XGRASS_ALLOWED_ORIGINS, 'https://chat.example.com', 'allowed origins');
}

function assertServerLoopback3100(server) {
  const ports = server.ports || [];
  eq(ports.length, 1, 'server must publish exactly one host port');
  const p = ports[0];
  eq(String(p.host_ip || ''), '127.0.0.1', 'server must bind 127.0.0.1 only');
  eq(String(p.published), '3100', 'server published port must be 3100');
  eq(Number(p.target), 3100, 'server target port must be 3100');
}

function assertProdCommon(prefix, tag, modeLabel, appPassword, rootPassword) {
  const server = service('server');
  eq(config.name, 'xgrass-control', 'project name');
  ok(!('caddy' in (config.services || {})), 'caddy service must be removed');
  eq(server.image, `${prefix}/xgrass-chat-server:${tag}`, `${modeLabel} server image`);
  eq(Object.keys(server.networks || {}).join(','), 'control', 'server networks must be only control');
  ok(!Object.prototype.hasOwnProperty.call(server.networks || {}, 'proxy'), 'server must not attach to proxy');
  ok(!config.networks || !Object.prototype.hasOwnProperty.call(config.networks, 'proxy'), 'control compose must not define a proxy network');
  assertServerLoopback3100(server);
  ok(!('caddy_data' in config.volumes) && !('caddy_config' in config.volumes), 'caddy volumes must be removed');
  if (config.services.frps) {
    eq(config.services.frps.image, `${prefix}/xgrass-frps:${tag}`, 'frps image');
  }
  noBuild(config);
  const expectedMysql = modeLabel === 'base' ? 'mysql:8.4' : `${prefix}/mysql:8.4`;
  assertMysqlWiring(server, expectedMysql, appPassword, rootPassword);
}

if (mode === 'prod-ctl-base') {
  const [prefix, tag, appPassword, rootPassword] = args;
  assertProdCommon(prefix, tag, 'base', appPassword, rootPassword);
  const ports = collectPorts();
  eq(ports.length, 1, 'default control stack must publish only loopback 3100');
  ok(ports.every(p => p.service === 'server' && p.host_ip === '127.0.0.1' && p.published === '3100'), 'only server 127.0.0.1:3100 may be published');
  const env = service('server').environment || {};
  eq(String(env.XGRASS_FRP_ENABLED), '0', 'FRP must default off');
}

else if (mode === 'prod-ctl-acr') {
  const [prefix, tag, appPassword, rootPassword] = args;
  assertProdCommon(prefix, tag, 'acr', appPassword, rootPassword);
  const ports = collectPorts();
  eq(ports.length, 1, 'default ACR control stack must publish only loopback 3100');
  ok(ports.every(p => p.service === 'server' && p.host_ip === '127.0.0.1' && p.published === '3100'), 'only server 127.0.0.1:3100 may be published');
  const env = service('server').environment || {};
  eq(String(env.XGRASS_FRP_ENABLED), '0', 'FRP must default off');
}

else if (mode === 'prod-ctl-acr-override') {
  const [prefix, tag, appPassword, rootPassword] = args;
  assertProdCommon(prefix, tag, 'acr-override', appPassword, rootPassword);
  const ports = collectPorts();
  eq(ports.length, 1, 'ACR override control stack must publish only loopback 3100');
  ok(ports.every(p => p.service === 'server' && p.host_ip === '127.0.0.1' && p.published === '3100'), 'only server 127.0.0.1:3100 may be published');
  ok(!service('server').image.includes('/xgrass-server:'), 'ACR overlay must ignore SERVER_IMAGE_NAME override');
}

else if (mode === 'prod-frp') {
  const [prefix, tag, frpIp, appPassword, rootPassword] = args;
  assertProdCommon(prefix, tag, 'frp', appPassword, rootPassword);
  const frps = service('frps');
  eq(frps.image, `${prefix}/xgrass-frps:${tag}`, 'frps image');
  ok((frps.profiles || []).includes('frp'), 'frps must use frp profile');
  const ports = collectPorts();
  eq(ports.length, 3, 'control loopback 3100, FRP_IP 7000 and loopback vhost 18080');
  ok(ports.some(p => p.service === 'server' && p.host_ip === '127.0.0.1' && p.published === '3100' && p.target === 3100), 'server loopback 3100 missing');
  ok(ports.some(p => p.service === 'frps' && p.host_ip === frpIp && p.target === 7000 && p.published === '7000'), 'frps missing FRP_IP 7000:7000 mapping');
  ok(ports.some(p => p.service === 'frps' && p.host_ip === '127.0.0.1' && p.target === 8080 && p.published === '18080'), 'frps vhost must map only 127.0.0.1:18080:8080');
  ok(!ports.some(p => p.target === 443 || p.published === '443' || p.target === 8443), 'frps must never publish host 443 or use https vhost');
  ok(!ports.some(p => p.service !== 'server' && p.service !== 'frps'), 'unexpected published service');
  const frpsEnv = frps.environment || {};
  ok(frpsEnv.XGRASS_FRPS_AUTH_TOKEN, 'frps requires a transport token');
  eq(frpsEnv.XGRASS_FRPS_TLS_CERT_FILE, '/etc/frp/tls/server.crt', 'frps control TLS cert path');
  eq(frpsEnv.XGRASS_FRPS_TLS_KEY_FILE, '/etc/frp/tls/server.key', 'frps control TLS key path');
}

else if (mode === 'node') {
  const [prefix, tag] = args;
  eq(config.name, 'xgrass-node', 'project name');
  const harness = service('harness');
  eq(harness.image, `${prefix}/xgrass-harness:${tag}`, 'harness image');
  eq(collectPorts().length, 0, 'node must not publish host ports');
  ok(!JSON.stringify(config).includes('docker.sock'), 'node must not mount the Docker socket');
  ok(config.volumes && Object.prototype.hasOwnProperty.call(config.volumes, 'harness_data'), 'harness_data volume preserved');
  const env = harness.environment || {};
  eq(env.XGRASS_SERVER_URL, 'https://chat-server.example.com', 'node server URL');
  eq(env.XGRASS_ALLOWED_ORIGINS, 'https://chat.example.com', 'node allowed origins');
  eq(String(env.XGRASS_FRP_ENABLED), '0', 'node FRP must default off');
  eq(env.XGRASS_FRP_TRANSPORT_TOKEN_FILE, '/etc/xgrass/certs/frps-token', 'node FRP token file is optional under the certs mount');
  eq(env.XGRASS_FRP_WEB_ORIGIN, 'https://chat.example.com', 'node FRP web origin');
  const nodeVolumes = (harness.volumes || []).map(v => typeof v === 'string' ? v : `${v.source}:${v.target}:${v.read_only ? 'ro' : 'rw'}`);
  ok(nodeVolumes.some(v => v.includes('/etc/xgrass/certs') && v.includes(':ro')), 'node certs/token directory must be read-only');
  ok(!nodeVolumes.some(v => v.includes('/run/secrets/frps_transport_token')), 'missing token file must not be a required bind mount');
  noBuild(config);
}

else if (mode === 'ci') {
  const [serverImage, frpsImage, caddyImage, httpPort, frpBindPort, frpHttpPort, appPassword, rootPassword] = args;
  ok(!('caddy_data' in (config.volumes || {})) && !('caddy_config' in (config.volumes || {})), 'CI must not define caddy volumes');
  const server = service('server');
  const caddy = service('caddy');
  const frps = service('frps');
  eq(server.image, serverImage, 'CI server image must be the loaded local image');
  eq(frps.image, frpsImage, 'CI frps image must be the loaded local image');
  eq(caddy.image, caddyImage, 'CI caddy image must equal the pinned digest');
  ok(!JSON.stringify(config).includes('crpi-'), 'CI rendered config must not reference ACR');
  eq(Object.keys(server.networks || {}).join(','), 'control', 'CI server networks must be only control');
  ok(!Object.prototype.hasOwnProperty.call(server.networks || {}, 'proxy'), 'CI server must not attach to proxy');
  ok(config.networks && Object.prototype.hasOwnProperty.call(config.networks, 'control'), 'CI top-level control network missing');
  ok(!config.networks || !Object.prototype.hasOwnProperty.call(config.networks, 'proxy'), 'CI must not define a proxy network');
  const ports = collectPorts();
  eq(ports.length, 3, 'CI must render exactly three loopback host ports');
  ok(ports.every(p => p.host_ip === '127.0.0.1'), 'CI host ports must bind loopback only');
  const hasPort = (svc, target, published) => ports.some(p =>
    p.service === svc && p.target === target && p.published === String(published));
  ok(hasPort('caddy', 80, httpPort), 'caddy HTTP loopback port missing');
  ok(hasPort('frps', 7000, frpBindPort), 'frps control loopback port missing');
  ok(hasPort('frps', 8080, frpHttpPort), 'frps HTTP vhost loopback port missing');
  ok(!ports.some(p => p.target === 443 || p.target === 8443), 'CI frps must not expose HTTPS vhost');
  ok(!ports.some(p => p.service === 'server'), 'CI server must not publish host ports');
  ok(!ports.some(p => p.service === 'mysql'), 'CI mysql must not publish host ports');
  eq(caddy.depends_on && caddy.depends_on.server && caddy.depends_on.server.condition, 'service_healthy', 'caddy must depend on healthy server');
  eq(Object.keys(caddy.networks || {}).join(','), 'control', 'CI caddy networks must be only control');
  const env = caddy.environment || {};
  eq(env.CHAT_WEB_SITE, 'http://chat.example.com', 'CI caddy web site');
  eq(env.CHAT_ADMIN_SITE, 'http://chat-admin.example.com', 'CI caddy admin site');
  eq(env.CHAT_API_SITE, 'http://chat-server.example.com', 'CI caddy API site');
  eq(env.CHAT_UPSTREAM, 'server:3100', 'CI caddy upstream');
  eq(env.CHAT_FRP_ASK_URL, 'http://server:3100/internal/caddy/ask', 'CI caddy FRP ask upstream');
  eq(env.CHAT_FRP_VHOST_UPSTREAM, 'frps:8080', 'CI caddy FRP vhost upstream');
  const mounts = (caddy.volumes || []).map(v => typeof v === 'string' ? v : `${v.source}:${v.target}`);
  ok(mounts.some(v => v.includes('Caddyfile') && v.includes('/etc/caddy/Caddyfile')), 'CI caddy must mount main Caddyfile');
  ok(mounts.some(v => v.includes('Caddyfile.site') && v.includes('/etc/caddy/Caddyfile.site')), 'CI caddy must mount Caddyfile.site');
  ok(mounts.some(v => v.includes('Caddyfile.nodes') && v.includes('/etc/caddy/Caddyfile.nodes')), 'CI caddy must mount Caddyfile.nodes');
  eq((caddy.ports || []).length, 1, 'CI caddy must have exactly one port mapping');
  ok((frps.profiles || []).includes('frp'), 'CI frps must use frp profile');
  assertMysqlWiring(server, 'mysql:8.4', appPassword, rootPassword);
  noBuild(config);
}

else if (mode === 'ci-node') {
  const [harnessImage] = args;
  const harness = service('harness');
  eq(harness.image, harnessImage, 'CI harness image must be the loaded local image');
  eq(collectPorts().length, 0, 'CI node must not publish host ports');
  ok(!JSON.stringify(config).includes('docker.sock'), 'CI node must not mount Docker socket');
  ok(!JSON.stringify(config).includes('crpi-'), 'CI node config must not reference ACR');
  noBuild(config);
}

else {
  fail(`unknown mode ${mode}`);
}
NODE
)"
node_config_check() {
  local mode="$1" file="$2"; shift 2
  node -e "$NODE_ASSERT" "$mode" "$@" < "$file"
}

cleanup() {
  local status=$?
  trap - EXIT
  set +e
  if [ "$status" -ne 0 ] && [ -f "$ENV_CTL" ]; then
    printf '[docker-smoke] FAILED (exit %s); sanitized diagnostics:\n' "$status" >&2
    control ps 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 20 >&2
    control logs --no-color --tail=40 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 80 >&2
    mysql_rebuild ps 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 20 >&2
    mysql_rebuild logs --no-color --tail=40 2>/dev/null | sed -E "$REDACT_EXPR" | tail -n 80 >&2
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
    if [ -f "$ENV_CTL_MYSQL" ]; then
      mysql_rebuild down --volumes --remove-orphans --timeout 10 >/dev/null 2>&1
    fi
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
    --noproxy '*' -sS --max-time 10 -w $'\n__SMOKE_META__%{http_code}|%{content_type}' "$@" "$url"
}
fetch_host() {
  local url="$1"; shift
  curl --noproxy '*' -sS --max-time 10 -w $'\n__SMOKE_META__%{http_code}|%{content_type}' "$@" "$url"
}
fetch_site() {
  local host="$1" path="$2"; shift 2
  fetch_host "http://127.0.0.1:${CI_CONTROL_HTTP_PORT}${path}" -H "Host: ${host}" "$@"
}
fetch_site_head() {
  local host="$1" path="$2"
  curl --noproxy '*' -sS --max-time 10 --head -o /dev/null -w '%{http_code}|%{content_type}' \
    -H "Host: ${host}" "http://127.0.0.1:${CI_CONTROL_HTTP_PORT}${path}"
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
wait_edge_ready() {
  local tries=0 raw=""
  while [ "$tries" -lt 60 ]; do
    raw="$(fetch_site "$SMOKE_WEB_HOST" "/" 2>/dev/null || true)"
    if [ -n "$raw" ]; then
      split_response "$raw"
      if [ "$RESP_STATUS" = "200" ]; then
        return 0
      fi
    fi
    tries=$((tries + 1))
    sleep 0.5
  done
  die "edge did not answer on 127.0.0.1:${CI_CONTROL_HTTP_PORT} in time"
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
# 1. Compose config validation (production ACR + CI isolated + node).
# ---------------------------------------------------------------------------
say "validating compose configuration and overrides"
cat >"$ENV_CTL_PROD" <<EOF
IMAGE_PREFIX=${ACR_PREFIX}
IMAGE_TAG=${ACR_TAG}
MYSQL_ROOT_PASSWORD=${SMOKE_DB_ROOT_PASSWORD}
MYSQL_PASSWORD=${SMOKE_DB_PASSWORD}
XGRASS_ALLOWED_ORIGINS=https://chat.example.com
XGRASS_FRP_ENABLED=0
XGRASS_FRP_ADDR=frps.example.com:7000
XGRASS_FRP_CONTROL_DOMAIN=frps.example.com
XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com
XGRASS_FRP_PUBLIC_SCHEME=https
XGRASS_FRP_PILOT_NODES=
XGRASS_FRP_TLS_DIR=${FRP_TLS_DIR}
EOF
cp "$ENV_CTL_PROD" "$ENV_CTL_PROD_OVERRIDE"
printf 'SERVER_IMAGE_NAME=xgrass-server\n' >>"$ENV_CTL_PROD_OVERRIDE"
cp "$ENV_CTL_PROD" "$ENV_CTL_PROD_FRP"
cat >>"$ENV_CTL_PROD_FRP" <<EOF
FRP_IP=127.0.0.2
XGRASS_FRPS_AUTH_TOKEN=${SMOKE_TOKEN}
EOF
grep -v '^MYSQL_ROOT_PASSWORD=' "$ENV_CTL_PROD" >"$ENV_MISSING_ROOT_PW"
grep -v '^MYSQL_PASSWORD=' "$ENV_CTL_PROD" >"$ENV_MISSING_APP_PW"
cat >"$ENV_NODE_PROD" <<EOF
IMAGE_PREFIX=${ACR_PREFIX}
IMAGE_TAG=${ACR_TAG}
XGRASS_SERVER_URL=https://chat-server.example.com
XGRASS_ALLOWED_ORIGINS=https://chat.example.com
XGRASS_TLS_CERT=/etc/xgrass/certs/node.crt
XGRASS_TLS_KEY=/etc/xgrass/certs/node.key
EOF
cat >"$ENV_MISSING_TAG" <<EOF
IMAGE_PREFIX=${ACR_PREFIX}
MYSQL_ROOT_PASSWORD=${SMOKE_DB_ROOT_PASSWORD}
MYSQL_PASSWORD=${SMOKE_DB_PASSWORD}
XGRASS_ALLOWED_ORIGINS=https://chat.example.com
EOF

# control default and control+acr, without FRP_IP.
compose_clean --env-file "$ENV_CTL_PROD" \
  -f deploy/docker/compose.control.yaml config -q
compose_clean --env-file "$ENV_CTL_PROD" \
  -f deploy/docker/compose.control.yaml config --format json >"$PROD_CTL_JSON"
node_config_check prod-ctl-base "$PROD_CTL_JSON" "$ACR_PREFIX" "$ACR_TAG" "$SMOKE_DB_PASSWORD" "$SMOKE_DB_ROOT_PASSWORD"

compose_clean --env-file "$ENV_CTL_PROD" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml config -q
compose_clean --env-file "$ENV_CTL_PROD" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml config --format json >"$PROD_CTL_ACR_JSON"
node_config_check prod-ctl-acr "$PROD_CTL_ACR_JSON" "$ACR_PREFIX" "$ACR_TAG" "$SMOKE_DB_PASSWORD" "$SMOKE_DB_ROOT_PASSWORD"

# ACR overlay must ignore a local SERVER_IMAGE_NAME override.
compose_clean --env-file "$ENV_CTL_PROD_OVERRIDE" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml config -q
compose_clean --env-file "$ENV_CTL_PROD_OVERRIDE" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml config --format json >"$PROD_CTL_OVERRIDE_JSON"
node_config_check prod-ctl-acr-override "$PROD_CTL_OVERRIDE_JSON" "$ACR_PREFIX" "$ACR_TAG" "$SMOKE_DB_PASSWORD" "$SMOKE_DB_ROOT_PASSWORD"

# FRP host port overlay requires FRP_IP; missing IP must fail.
expect_config_fail "control+acr+frp without FRP_IP" \
  compose_clean --env-file "$ENV_CTL_PROD" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml \
  -f deploy/docker/compose.frp.yaml --profile frp config -q
compose_clean --env-file "$ENV_CTL_PROD_FRP" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml \
  -f deploy/docker/compose.frp.yaml --profile frp config -q
compose_clean --env-file "$ENV_CTL_PROD_FRP" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml \
  -f deploy/docker/compose.frp.yaml --profile frp config --format json >"$PROD_CTL_FRP_JSON"
node_config_check prod-frp "$PROD_CTL_FRP_JSON" "$ACR_PREFIX" "$ACR_TAG" "127.0.0.2" "$SMOKE_DB_PASSWORD" "$SMOKE_DB_ROOT_PASSWORD"

# Required IMAGE_TAG must fail for base control, ACR overlay and node.
expect_config_fail "base control without IMAGE_TAG" \
  compose_clean --env-file "$ENV_MISSING_TAG" \
  -f deploy/docker/compose.control.yaml config -q
expect_config_fail "control+acr without IMAGE_TAG" \
  compose_clean --env-file "$ENV_MISSING_TAG" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml config -q
expect_config_fail "node without IMAGE_TAG" \
  compose_clean --env-file "$ENV_MISSING_TAG" \
  -f deploy/docker/compose.node.yaml config -q

# Both MySQL passwords are required; each negative only omits its target var.
expect_config_fail "base control without MYSQL_ROOT_PASSWORD" \
  compose_clean --env-file "$ENV_MISSING_ROOT_PW" \
  -f deploy/docker/compose.control.yaml config -q
expect_config_fail "base control without MYSQL_PASSWORD" \
  compose_clean --env-file "$ENV_MISSING_APP_PW" \
  -f deploy/docker/compose.control.yaml config -q
expect_config_fail "control+acr without MYSQL_ROOT_PASSWORD" \
  compose_clean --env-file "$ENV_MISSING_ROOT_PW" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml config -q
expect_config_fail "control+acr without MYSQL_PASSWORD" \
  compose_clean --env-file "$ENV_MISSING_APP_PW" \
  -f deploy/docker/compose.control.yaml -f deploy/docker/compose.acr.yaml config -q

# Node production config.
compose_clean --env-file "$ENV_NODE_PROD" \
  -f deploy/docker/compose.node.yaml config -q
compose_clean --env-file "$ENV_NODE_PROD" \
  -f deploy/docker/compose.node.yaml config --format json >"$PROD_NODE_JSON"
node_config_check node "$PROD_NODE_JSON" "$ACR_PREFIX" "$ACR_TAG"

# CI isolated stack (local loaded images only).
cat >"$ENV_CTL" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
SERVER_IMAGE_NAME=xgrass-server
MYSQL_ROOT_PASSWORD=${SMOKE_DB_ROOT_PASSWORD}
MYSQL_PASSWORD=${SMOKE_DB_PASSWORD}
XGRASS_ALLOWED_ORIGINS=https://chat.example.com
XGRASS_FRP_ENABLED=0
XGRASS_FRP_ADDR=frps.example.com:7000
XGRASS_FRP_CONTROL_DOMAIN=frps.example.com
XGRASS_FRP_NODE_DOMAIN_SUFFIX=nodes.example.com
XGRASS_FRP_PUBLIC_SCHEME=https
XGRASS_FRP_PILOT_NODES=
XGRASS_FRPS_AUTH_TOKEN=${SMOKE_TOKEN}
XGRASS_FRP_TLS_DIR=${FRP_TLS_DIR}
CI_CONTROL_HTTP_PORT=${CI_CONTROL_HTTP_PORT}
CI_FRP_BIND_PORT=${CI_FRP_BIND_PORT}
CI_FRP_HTTP_PORT=${CI_FRP_HTTP_PORT}
XGRASS_CONTROL_DATA_DIR=${DATA_CTL}
EOF
mkdir -p "$DATA_CTL/server" "$DATA_CTL/mysql" "$DATA_MYSQL_REBUILD/server" "$DATA_MYSQL_REBUILD/mysql"
grep -v '^XGRASS_CONTROL_DATA_DIR=' "$ENV_CTL" >"$ENV_CTL_MYSQL"
printf 'XGRASS_CONTROL_DATA_DIR=%s\n' "$DATA_MYSQL_REBUILD" >>"$ENV_CTL_MYSQL"
cat >"$ENV_NODE" <<EOF
IMAGE_PREFIX=${IMAGE_PREFIX}
IMAGE_TAG=${IMAGE_TAG}
XGRASS_SERVER_URL=
XGRASS_ALLOWED_ORIGINS=https://chat.example.com
XGRASS_TLS_CERT=
XGRASS_TLS_KEY=
EOF
control config -q
control --profile frp config -q
node_stack config -q
control --profile frp config --format json >"$CI_CTL_JSON"
node_stack config --format json >"$CI_NODE_JSON"
node_config_check ci "$CI_CTL_JSON" \
  "$SERVER_IMAGE" "$FRPS_IMAGE" "$CADDY_IMAGE" \
  "$CI_CONTROL_HTTP_PORT" "$CI_FRP_BIND_PORT" "$CI_FRP_HTTP_PORT" \
  "$SMOKE_DB_PASSWORD" "$SMOKE_DB_ROOT_PASSWORD"
node_config_check ci-node "$CI_NODE_JSON" "$HARNESS_IMAGE"

# ---------------------------------------------------------------------------
# 2. Image metadata, non-root, binaries and config tools.
# ---------------------------------------------------------------------------
say "checking image user, binaries, versions and built-in assets"
check_images=("server:$SERVER_IMAGE" "frps:$FRPS_IMAGE")
if [ "$INCLUDE_HARNESS" = "1" ]; then
  check_images+=("harness:$HARNESS_IMAGE")
fi
for pair in "${check_images[@]}"; do
  label="${pair%%:*}"
  image="${pair#*:}"
  user="$(docker image inspect --format '{{.Config.User}}' "$image")"
  [ "$user" = "10001:10001" ] || die "$label image must run as 10001:10001 (got '$user')"
  uid="$(docker run --rm --entrypoint id "$image" -u)"
  gid="$(docker run --rm --entrypoint id "$image" -g)"
  [ "$uid" = "10001" ] && [ "$gid" = "10001" ] || die "$label image effective uid/gid is not 10001"
done
stopsignal_images=("server:$SERVER_IMAGE")
if [ "$INCLUDE_HARNESS" = "1" ]; then
  stopsignal_images+=("harness:$HARNESS_IMAGE")
fi
for label_image in "${stopsignal_images[@]}"; do
  label="${label_image%%:*}"
  image="${label_image#*:}"
  stopsignal="$(docker image inspect --format '{{.Config.StopSignal}}' "$image")"
  [ "$stopsignal" = "SIGINT" ] || die "$label image STOPSIGNAL must be SIGINT (got '$stopsignal')"
done

docker run --rm --entrypoint sh "$SERVER_IMAGE" -c \
  'test -x /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/xgrass-harness && test ! -e /usr/local/bin/frpc && test ! -e /usr/local/bin/frps && test -s /app/ui/index.html && test -s /app/admin/index.html && test -s /app/THIRD_PARTY_NOTICES.md'
docker run --rm --entrypoint sh "$FRPS_IMAGE" -c \
  'test -x /usr/local/bin/frps && test ! -e /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/xgrass-harness && test ! -e /usr/local/bin/frpc && test -s /app/THIRD_PARTY_NOTICES.md'
if [ "$INCLUDE_HARNESS" = "1" ]; then
  docker run --rm --entrypoint sh "$HARNESS_IMAGE" -c \
    'test -x /usr/local/bin/xgrass-harness && test -x /usr/local/bin/frpc && test ! -e /usr/local/bin/xgrass-server && test ! -e /usr/local/bin/frps && test -s /app/built-in-apps/tasks/app/app.json && test -s /app/built-in-skills/app-development/SKILL.md && test -s /app/THIRD_PARTY_NOTICES.md'
fi

frps_v="$(docker run --rm "$FRPS_IMAGE" -v 2>&1 | tr -d '\r' | tail -n 1)"
[ "$frps_v" = "0.72.1" ] || die "frps -v expected 0.72.1, got '$frps_v'"
if [ "$INCLUDE_HARNESS" = "1" ]; then
  frpc_v="$(docker run --rm --entrypoint /usr/local/bin/frpc "$HARNESS_IMAGE" -v 2>&1 | tr -d '\r' | tail -n 1)"
  [ "$frpc_v" = "0.72.1" ] || die "frpc -v expected 0.72.1, got '$frpc_v'"
fi
docker run --rm -e XGRASS_FRPS_AUTH_TOKEN="$SMOKE_TOKEN" \
  -e XGRASS_FRPS_TLS_CERT_FILE=/etc/frp/tls/server.crt \
  -e XGRASS_FRPS_TLS_KEY_FILE=/etc/frp/tls/server.key \
  -v "$ROOT/deploy/docker/frps.toml:/etc/frp/frps.toml:ro" \
  "$FRPS_IMAGE" verify -c /etc/frp/frps.toml >/dev/null

if ! docker run --rm \
  -e CHAT_WEB_SITE="http://${SMOKE_WEB_HOST}" \
  -e CHAT_ADMIN_SITE="http://${SMOKE_ADMIN_HOST}" \
  -e CHAT_API_SITE="http://${SMOKE_API_HOST}" \
  -e CHAT_UPSTREAM="server:3100" \
  -e CHAT_FRP_ASK_URL="http://server:3100/internal/caddy/ask" \
  -e CHAT_FRP_VHOST_UPSTREAM="frps:8080" \
  -v "$ROOT/deploy/docker/Caddyfile:/etc/caddy/Caddyfile:ro" \
  -v "$ROOT/deploy/docker/Caddyfile.site:/etc/caddy/Caddyfile.site:ro" \
  -v "$ROOT/deploy/docker/Caddyfile.nodes:/etc/caddy/Caddyfile.nodes:ro" \
  "$CADDY_IMAGE" caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile; then
  die "caddy validate failed for smoke Caddyfile + Caddyfile.site + Caddyfile.nodes"
fi

docker volume create "$VOL_CHECK" >/dev/null
check_vol_images=("$SERVER_IMAGE" "$FRPS_IMAGE")
if [ "$INCLUDE_HARNESS" = "1" ]; then
  check_vol_images+=("$HARNESS_IMAGE")
fi
for image in "${check_vol_images[@]}"; do
  docker run --rm --entrypoint sh -v "$VOL_CHECK:/data" "$image" \
    -c 'test -w /data && test -w "$HOME" && touch /data/.smoke-write && rm /data/.smoke-write'
done
docker volume rm "$VOL_CHECK" >/dev/null

# ---------------------------------------------------------------------------
# 3. Isolated control stack with frps profile and CI caddy, probes and recovery.
# ---------------------------------------------------------------------------
say "starting isolated control plane with MySQL, frps profile and smoke caddy"
control --profile frp up -d --wait --wait-timeout 180
server_cid="$(control ps -q server)"
mysql_cid="$(control ps -q mysql)"
caddy_cid="$(control ps -q caddy)"
frps_cid="$(control ps -q frps)"
[ -n "$server_cid" ] && [ -n "$mysql_cid" ] && [ -n "$caddy_cid" ] && [ -n "$frps_cid" ] || die "missing control containers"
wait_healthy "$mysql_cid" "mysql"
[ "$(docker inspect --format '{{.State.Status}}' "$server_cid")" = "running" ] || die "server is not running"
[ "$(docker inspect --format '{{if .State.Health}}{{.State.Health.Status}}{{end}}' "$server_cid")" = "healthy" ] || die "server is not healthy"
[ "$(docker inspect --format '{{.State.Status}}' "$caddy_cid")" = "running" ] || die "caddy is not running"
[ "$(docker inspect --format '{{.State.Status}}' "$frps_cid")" = "running" ] || die "frps is not running"
[ -z "$(docker port "$server_cid" 2>/dev/null || true)" ] || die "server must not publish host ports"
[ -z "$(docker port "$mysql_cid" 2>/dev/null || true)" ] || die "mysql must not publish host ports"
control exec -T server sh -c 'test ! -e /data/server.db && test ! -e /data/server.db-wal && test ! -e /data/server.db-shm' \
  || die "fresh server_data volume must not contain SQLite server.db files"
net_ctl="${CTL_PROJECT}_control"
wait_edge_ready

raw="$(fetch_docker "$net_ctl" "http://server:3100/health")" || die "same-network probe to server:3100 failed"
split_response "$raw"
expect_json 200 "internal /health"
[ "$RESP_BODY" = '{"ok":true}' ] || die "internal /health body must be exactly {\"ok\":true}"

say "checking Web domain (${SMOKE_WEB_HOST}) routing"
raw="$(fetch_site "$SMOKE_WEB_HOST" "/")" || die "Web GET / failed"
split_response "$raw"
expect_status 200 "Web /"
[[ "$RESP_CTYPE" == *text/html* ]] || die "Web / must be HTML (got '$RESP_CTYPE')"
contains "$RESP_BODY" '<div id="root">' "Web / must serve the SPA index"
index_body="$RESP_BODY"

asset_path="$(printf '%s' "$index_body" | grep -oE '/assets/[A-Za-z0-9._-]+\.js' | head -n 1 || true)"
[ -n "$asset_path" ] || die "could not find built JS asset in index.html"
raw="$(fetch_site "$SMOKE_WEB_HOST" "$asset_path")" || die "Web GET asset failed"
split_response "$raw"
expect_status 200 "Web asset $asset_path"
[[ "$RESP_CTYPE" == *javascript* ]] || die "asset content-type must be JavaScript (got '$RESP_CTYPE')"
[ -n "$RESP_BODY" ] || die "asset body is empty"

raw="$(fetch_site "$SMOKE_WEB_HOST" "/favicon.svg")" || die "Web GET favicon failed"
split_response "$raw"
expect_status 200 "Web favicon.svg"
[[ "$RESP_CTYPE" == *svg* ]] || die "favicon content-type must be SVG (got '$RESP_CTYPE')"
contains "$RESP_BODY" '<svg' "favicon must be a real static file"

raw="$(fetch_site "$SMOKE_WEB_HOST" "/some/spa/deep/link")" || die "Web SPA deep link failed"
split_response "$raw"
expect_status 200 "Web SPA deep link"
[[ "$RESP_CTYPE" == *text/html* ]] || die "Web SPA deep link must be HTML"
contains "$RESP_BODY" '<div id="root">' "Web SPA deep link must fall back to index.html"

head_meta="$(fetch_site_head "$SMOKE_WEB_HOST" "/")" || die "Web HEAD / failed"
head_status="${head_meta%%|*}"
head_ctype="${head_meta#*|}"
[ "$head_status" = "200" ] || die "Web HEAD /: expected HTTP 200, got $head_status"
[[ "$head_ctype" == *text/html* ]] || die "Web HEAD / must be HTML (got '$head_ctype')"

raw="$(fetch_site "$SMOKE_WEB_HOST" "/not-an-api" -X POST --data 'smoke')" || die "Web POST non-API failed"
split_response "$raw"
expect_status 405 "Web POST non-API"
not_contains "$RESP_BODY" '<div id="root">' "Web POST non-API must not serve SPA"

raw="$(fetch_site "$SMOKE_WEB_HOST" "/v10/test" -X POST --data 'smoke')" || die "Web POST /v10/test failed"
split_response "$raw"
expect_status 405 "Web POST /v10/test"
not_contains "$RESP_BODY" '"code":"not_found"' "Web /v10 must not be treated as /v1 API"

raw="$(fetch_site "$SMOKE_WEB_HOST" "/v1/unknown-smoke-route")" || die "Web unknown API request failed"
split_response "$raw"
expect_json 404 "Web unknown API"
contains "$RESP_BODY" '"code":"not_found"' "unknown API must return JSON 404 code not_found"
not_contains "$RESP_BODY" '<div id="root">' "unknown API must not fall back to SPA"

raw="$(fetch_site "$SMOKE_WEB_HOST" "/v1/auth/me")" || die "Web protected API request failed"
split_response "$raw"
expect_json 401 "Web anonymous protected API"
contains "$RESP_BODY" '"code"' "anonymous protected API must return JSON error code"

say "checking Admin domain (${SMOKE_ADMIN_HOST}) routing"
raw="$(fetch_site "$SMOKE_ADMIN_HOST" "/")" || die "Admin GET / failed"
split_response "$raw"
expect_status 200 "Admin /"
[[ "$RESP_CTYPE" == *text/html* ]] || die "Admin / must be HTML (got '$RESP_CTYPE')"
contains "$RESP_BODY" '<div id="root">' "Admin / must serve the admin SPA index"
raw="$(fetch_site "$SMOKE_ADMIN_HOST" "/some/admin/route")" || die "Admin SPA deep link failed"
split_response "$raw"
expect_status 200 "Admin SPA deep link"
contains "$RESP_BODY" '<div id="root">' "Admin deep link must fall back to admin index.html"
raw="$(fetch_site "$SMOKE_ADMIN_HOST" "/v1/auth/me")" || die "Admin protected API request failed"
split_response "$raw"
expect_json 401 "Admin anonymous protected API"
raw="$(fetch_site "$SMOKE_ADMIN_HOST" "/health")" || die "Admin blocked /health request failed"
split_response "$raw"
expect_status 404 "Admin blocked /health"

say "checking API domain (${SMOKE_API_HOST}) routing"
raw="$(fetch_site "$SMOKE_API_HOST" "/v1/unknown-smoke-route")" || die "API domain unknown API request failed"
split_response "$raw"
expect_json 404 "API domain unknown API"
contains "$RESP_BODY" '"code":"not_found"' "API domain unknown API must return JSON 404 code not_found"
not_contains "$RESP_BODY" '<div id="root">' "API domain unknown API must not serve SPA"

raw="$(fetch_site "$SMOKE_API_HOST" "/v1/auth/me")" || die "API domain protected API request failed"
split_response "$raw"
expect_json 401 "API domain anonymous protected API"
contains "$RESP_BODY" '"code"' "API domain anonymous protected API must return JSON error code"

for api_path in "/" "/favicon.svg" "/some/spa/deep/link" "/v10/test"; do
  raw="$(fetch_site "$SMOKE_API_HOST" "$api_path")" || die "API domain $api_path request failed"
  split_response "$raw"
  expect_status 404 "API domain $api_path"
  not_contains "$RESP_BODY" '<div id="root">' "API domain $api_path must not serve SPA"
  [[ "$RESP_CTYPE" != *application/json* ]] || die "API domain $api_path must be rejected at the edge, not proxied JSON"
  if [ "$api_path" = "/favicon.svg" ]; then
    not_contains "$RESP_BODY" '<svg' "API domain static assets must not be served"
  fi
done

for host in "$SMOKE_WEB_HOST" "$SMOKE_API_HOST"; do
  for blocked_path in /internal /internal/frp-plugin /internal/anything /health /health/anything; do
    raw="$(fetch_site "$host" "$blocked_path")" || die "$host blocked $blocked_path request failed"
    split_response "$raw"
    expect_status 404 "$host blocked $blocked_path"
    [[ "$RESP_CTYPE" != *application/json* ]] || die "$host $blocked_path must be blocked at the edge, not proxied JSON"
    not_contains "$RESP_BODY" '<div id="root">' "$host blocked $blocked_path must not serve SPA"
    not_contains "$RESP_BODY" '"ok":true' "$host blocked $blocked_path must not expose health"
  done
  for bare_api in /v1 /v1/; do
    raw="$(fetch_site "$host" "$bare_api")" || die "$host bare API $bare_api request failed"
    split_response "$raw"
    expect_status 404 "$host bare API $bare_api"
    [[ "$RESP_CTYPE" != *application/json* ]] || die "$host bare API $bare_api must be edge 404, not Server JSON"
    not_contains "$RESP_BODY" '<div id="root">' "$host bare API $bare_api must not serve SPA"
  done
  raw="$(fetch_site "$host" "/internal/frp-plugin" -X POST -H 'Content-Type: application/json' \
    --data '{"op":"Login","content":{"metas":{"xgrass_proxy":"smoke","xgrass_credential":"smoke"}}}')" \
    || die "$host POST /internal/frp-plugin failed"
  split_response "$raw"
  expect_status 404 "$host POST /internal/frp-plugin"
  [[ "$RESP_CTYPE" != *application/json* ]] || die "$host POST plugin must be blocked at the edge"
  not_contains "$RESP_BODY" '"reject"' "$host POST plugin route must not return plugin JSON"
done
raw="$(fetch_site "$SMOKE_API_HOST" "/health" -X POST --data 'smoke')" || die "API domain POST /health failed"
split_response "$raw"
expect_status 404 "API domain POST /health"
[[ "$RESP_CTYPE" != *application/json* ]] || die "API domain POST /health must be blocked at the edge"
not_contains "$RESP_BODY" '"ok":true' "API domain POST /health must not expose health"

raw="$(fetch_docker "$net_ctl" "http://server:3100/internal/frp-plugin" -X POST \
  -H 'Content-Type: application/json' \
  --data '{"op":"Login","content":{"metas":{"xgrass_proxy":"smoke-invalid","xgrass_credential":"smoke-invalid"}}}')" \
  || die "internal invalid plugin Login failed"
split_response "$raw"
expect_json 200 "internal invalid Login"
contains "$RESP_BODY" '"reject":true' "invalid Login must be rejected by the plugin"

raw="$(fetch_docker "$net_ctl" "http://server:3100/internal/frp-plugin" -X POST \
  -H 'Content-Type: application/json' --data 'not-json')" \
  || die "internal malformed plugin request failed"
split_response "$raw"
expect_json 200 "internal malformed plugin request"
contains "$RESP_BODY" '"reject":true' "malformed plugin request must be rejected"

raw="$(fetch_docker "$net_ctl" "http://server:3100/internal/caddy/ask?domain=unknown.nodes.example.com")" \
  || die "internal caddy ask check failed"
split_response "$raw"
expect_status 404 "caddy ask unknown node domain"
raw="$(fetch_docker "$net_ctl" "http://server:3100/internal/edge/authorize")" \
  || die "internal edge authorize check failed"
split_response "$raw"
expect_json 403 "edge authorize without assigned host/SNI"

say "verifying Server volume persistence across recreate"
code_out="$(control exec -T server xgrass-server enroll-code --ttl-minutes 5)"
code="$(printf '%s' "$code_out" | grep -oE 'xe_[A-Za-z0-9_-]+' | head -n 1 || true)"
unset code_out
[ -n "$code" ] || die "failed to obtain one-time enroll code"
old_server_cid="$server_cid"
old_mysql_cid="$mysql_cid"
before_key_hash="$(control exec -T server sha256sum /data/server-master.key | awk '{print $1}')"
[ -n "$before_key_hash" ] || die "server master key missing before recreate"
control up -d --force-recreate --no-deps --wait --wait-timeout 120 server
server_cid="$(control ps -q server)"
mysql_cid="$(control ps -q mysql)"
[ "$server_cid" != "$old_server_cid" ] || die "server was not recreated"
[ "$mysql_cid" = "$old_mysql_cid" ] || die "mysql container must not change when recreating only server"
wait_healthy "$server_cid" "recreated server"
after_key_hash="$(control exec -T server sha256sum /data/server-master.key | awk '{print $1}')"
[ "$after_key_hash" = "$before_key_hash" ] || die "server master key file content changed across recreate"
unset before_key_hash after_key_hash
control exec -T server sh -c 'test ! -e /data/server.db && test ! -e /data/server.db-wal && test ! -e /data/server.db-shm' \
  || die "server_data volume must still not contain SQLite server.db files"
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
# 4. Optional Harness container checks (skipped unless SMOKE_INCLUDE_HARNESS=1).
# ---------------------------------------------------------------------------
if [ "$INCLUDE_HARNESS" = "1" ]; then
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
    -e XGRASS_ALLOWED_ORIGINS=https://chat.example.com \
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
  -e XGRASS_ALLOWED_ORIGINS=https://chat.example.com \
  "$HARNESS_IMAGE" >/dev/null
[ -z "$(docker port "$NODE_NAME" 2>/dev/null || true)" ] || die "started harness must not publish host ports"
wait_meta_401 "$NODE_NAME"
expect_json 401 "enrolled harness /api/meta without credentials"
sleep 2
[ "$(docker inspect --format '{{.State.Running}}' "$NODE_NAME")" = "true" ] || die "enrolled harness exited after startup"
docker stop -t 10 "$NODE_NAME" >/dev/null
[ "$(docker inspect --format '{{.State.ExitCode}}' "$NODE_NAME")" = "0" ] || die "enrolled harness did not stop cleanly on SIGINT"
else
  say "skipping Harness container checks (set SMOKE_INCLUDE_HARNESS=1 with a loaded $HARNESS_IMAGE to enable)"
fi

# ---------------------------------------------------------------------------
# 6. MySQL volume-preserving recreate in a separate temporary project.
# ---------------------------------------------------------------------------
say "checking MySQL volume-preserving recreate and data retrieval in a temporary project"
mysql_rebuild up -d --wait --wait-timeout 180 mysql server >/dev/null
mysql_rebuild_server_cid="$(mysql_rebuild ps -q server)"
mysql_rebuild_mysql_cid="$(mysql_rebuild ps -q mysql)"
[ -n "$mysql_rebuild_server_cid" ] && [ -n "$mysql_rebuild_mysql_cid" ] || die "missing temporary MySQL rebuild containers"
wait_healthy "$mysql_rebuild_mysql_cid" "temporary mysql"
[ -z "$(docker port "$mysql_rebuild_mysql_cid" 2>/dev/null || true)" ] || die "temporary mysql must not publish host ports"
mysql_rebuild exec -T server xgrass-server create-user --email persist@example.com --password 'smoke-password-123' >/dev/null \
  || die "create-user before MySQL recreate failed"
mysql_volume_before="$(docker inspect --format '{{range .Mounts}}{{if eq .Destination "/var/lib/mysql"}}{{.Source}}{{end}}{{end}}' "$mysql_rebuild_mysql_cid")"
[ -n "$mysql_volume_before" ] || die "temporary mysql data directory missing"
mysql_rebuild up -d --force-recreate --no-deps --wait --wait-timeout 180 mysql >/dev/null \
  || die "force-recreate temporary mysql failed"
mysql_rebuild_mysql_cid_after="$(mysql_rebuild ps -q mysql)"
[ "$mysql_rebuild_mysql_cid_after" != "$mysql_rebuild_mysql_cid" ] || die "temporary mysql was not recreated"
mysql_volume_after="$(docker inspect --format '{{range .Mounts}}{{if eq .Destination "/var/lib/mysql"}}{{.Source}}{{end}}{{end}}' "$mysql_rebuild_mysql_cid_after")"
[ "$mysql_volume_after" = "$mysql_volume_before" ] || die "temporary mysql data directory changed across recreate"
mysql_rebuild up -d --force-recreate --no-deps --wait --wait-timeout 120 server >/dev/null \
  || die "recreate server after MySQL recreate failed"
rebuild_net="${MYSQL_REBUILD_PROJECT}_control"
raw="$(docker run --rm --network "$rebuild_net" --entrypoint curl "$SERVER_IMAGE" \
  --noproxy '*' -sS --max-time 10 -w $'\n__SMOKE_META__%{http_code}|%{content_type}' \
  -X POST -H 'Content-Type: application/json' \
  --data '{"email":"persist@example.com","password":"smoke-password-123","client":"desktop"}' \
  http://server:3100/v1/auth/login)" || die "login after MySQL volume-preserving recreate failed"
split_response "$raw"
expect_json 200 "login after MySQL volume-preserving recreate"
contains "$RESP_BODY" '"email":"persist@example.com"' "account data must survive MySQL volume-preserving recreate"
unset raw RESP_BODY mysql_volume_before mysql_volume_after
mysql_rebuild down --volumes --remove-orphans --timeout 10 >/dev/null 2>&1

say "PASS: all Docker smoke assertions succeeded"
