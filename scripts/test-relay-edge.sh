#!/usr/bin/env bash
# Isolated verification for .github/workflows/relay-edge.yml apply script.
# Requires Docker and the caddy:2-alpine image. Runs a throwaway Caddy container
# with a temporary sites directory; never touches production.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
workflow="$repo_root/.github/workflows/relay-edge.yml"
image="${CADDY_IMAGE:-caddy:2-alpine}"
real_docker="$(command -v docker)"
tmp="$(mktemp -d /tmp/relay-edge-test.XXXXXXXX)"
docker_path() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -w "$1"
  else
    printf '%s' "$1"
  fi
}
cid=""
cleanup() {
  if [ -n "$cid" ]; then "$real_docker" rm -f "$cid" >/dev/null 2>&1 || true; fi
  rm -rf -- "$tmp"
}
trap cleanup EXIT

fail() { echo "FAIL: $*" >&2; exit 1; }
pass() { echo "ok - $*"; }

# Extract the remote script block from the workflow.
awk '
  /^          script: \|$/ { inside=1; next }
  inside {
    if ($0 ~ /^            /) { sub(/^            /, ""); print; next }
    if ($0 ~ /^[[:space:]]*$/) { print ""; next }
    exit
  }
' "$workflow" > "$tmp/apply.sh"
grep -q 'enable|disable|rollback' "$tmp/apply.sh" || fail "could not extract apply script"

sites_src="$tmp/sites-src"
mkdir -p "$sites_src"
cat > "$sites_src/Caddyfile.site" <<'EOF'
http://web.test:18080 {
	respond "web-ok"
}
http://admin.test:18080 {
	respond "admin-ok"
}
EOF
cat > "$sites_src/Caddyfile.nodes" <<'EOF'
http://node.test:18080 {
	respond "node-ok"
}
EOF
cat > "$sites_src/Caddyfile.initial" <<'EOF'
http://web.test:18080 {
	respond "old-web"
}
EOF
cat > "$sites_src/Caddyfile.invalid-nodes" <<'EOF'
http://node.test:18080 {
	this_is_not_valid
EOF
b64() { base64 -w0 "$1"; }
sha() { sha256sum "$1" | cut -d' ' -f1; }
SITE_B64="$(b64 "$sites_src/Caddyfile.site")"
NODES_B64="$(b64 "$sites_src/Caddyfile.nodes")"
SITE_SHA256="$(sha "$sites_src/Caddyfile.site")"
NODES_SHA256="$(sha "$sites_src/Caddyfile.nodes")"

# Docker wrapper that can simulate reload failures.
mkdir -p "$tmp/bin"
cat > "$tmp/bin/docker" <<EOF
#!/bin/sh
# Git bash otherwise rewrites /etc/caddy/... into C:/Program Files/Git/etc/caddy/...
export MSYS_NO_PATHCONV=1
export MSYS2_ARG_CONV_EXCL="*"
case "\$*" in
  *"caddy reload"*)
    if [ -f "$tmp/fail-reload-once" ]; then
      rm -f "$tmp/fail-reload-once"
      echo "simulated reload failure" >&2
      exit 1
    fi
    if [ -f "$tmp/fail-reload-always" ]; then
      echo "simulated persistent reload failure" >&2
      exit 1
    fi
    ;;
esac
exec "$real_docker" "\$@"
EOF
chmod +x "$tmp/bin/docker"

sites="$tmp/host-sites"
start_stack() {
  rm -rf "$tmp/host-sites" "$tmp/caddy-config" "$tmp/fail-reload-once" "$tmp/fail-reload-always"
  mkdir -p "$sites" "$tmp/caddy-config/sites"
  cp "$sites_src/Caddyfile.initial" "$sites/chat.caddy"
  cat > "$tmp/caddy-config/Caddyfile" <<'EOF'
{
	admin 127.0.0.1:2019
}
import /etc/caddy/sites/*.caddy
EOF
  cid="$("$real_docker" run -d --rm \
    -v "$(docker_path "$tmp/caddy-config"):/etc/caddy" \
    -v "$(docker_path "$sites"):/etc/caddy/sites" \
    "$image")"
  for _ in $(seq 1 50); do
    if "$real_docker" exec "$cid" wget -q -O - --header 'Host: web.test' http://127.0.0.1:18080/ 2>/dev/null | grep -q 'old-web'; then
      return 0
    fi
    sleep 0.2
  done
  "$real_docker" logs "$cid" >&2 || true
  fail "isolated Caddy did not start"
}
stop_stack() {
  if [ -n "$cid" ]; then "$real_docker" rm -f "$cid" >/dev/null 2>&1 || true; cid=""; fi
}

fetch() { # host path
  "$real_docker" exec "$cid" wget -q -O - --header "Host: $1" "http://127.0.0.1:18080$2" 2>/dev/null || true
}
run_apply() { # action [extra env assignments...]
  local action="$1"; shift
  env ACTION="$action" REASON="isolated test" RUN_ID="42" RUN_ATTEMPT="1" \
    EDGE_CONTAINER_ID="$cid" \
    SITE_B64="${SITE_B64_OVERRIDE-$SITE_B64}" \
    NODES_B64="${NODES_B64_OVERRIDE-$NODES_B64}" \
    SITE_SHA256="${SITE_SHA256_OVERRIDE-$SITE_SHA256}" \
    NODES_SHA256="${NODES_SHA256_OVERRIDE-$NODES_SHA256}" \
    PATH="$tmp/bin:$PATH" "$@" bash "$tmp/apply.sh" 2>&1
}
assert_live() { # expected chat content marker, expect_nodes yes|no
  local web; web="$(fetch web.test /)"
  [ "$web" = "$1" ] || fail "web expected '$1' got '$web'"
  local admin; admin="$(fetch admin.test /)"
  if [ "$1" = "web-ok" ]; then
    [ "$admin" = "admin-ok" ] || fail "admin expected 'admin-ok' got '$admin'"
  fi
  if [ "$2" = yes ]; then
    local node; node="$(fetch node.test /)"
    [ "$node" = "node-ok" ] || fail "node expected 'node-ok' got '$node'"
  else
    local node; node="$(fetch node.test /)"
    [ "$node" != "node-ok" ] || fail "node should not be served"
  fi
}

# 1. enable -> repeat enable -> disable -> rollback chain.
start_stack
out="$(run_apply enable)" || fail "first enable failed: $out"
assert_live web-ok yes
cmp -s "$sites/chat.caddy" "$sites_src/Caddyfile.site" || fail "chat.caddy not updated"
cmp -s "$sites/nodes.caddy" "$sites_src/Caddyfile.nodes" || fail "nodes.caddy not installed"
[ "$(find "$sites/.backup" -maxdepth 2 -name verified | wc -l)" -eq 1 ] || fail "enable batch not marked verified"
pass "first enable installs and serves both fragments"

out="$(run_apply enable)" || fail "repeat enable failed: $out"
assert_live web-ok yes
[ "$(find "$sites/.backup" -maxdepth 2 -name verified | wc -l)" -eq 2 ] || fail "repeat enable did not snapshot"
pass "repeat enable succeeds"

out="$(run_apply disable)" || fail "disable failed: $out"
assert_live web-ok no
[ ! -f "$sites/nodes.caddy" ] || fail "disable left nodes.caddy"
cmp -s "$sites/chat.caddy" "$sites_src/Caddyfile.site" || fail "disable changed chat.caddy"
pass "disable removes only node site; Web/Admin stay up"

out="$(run_apply rollback)" || fail "rollback after disable failed: $out"
assert_live web-ok yes
pass "rollback restores latest batch (re-enables node site)"

out="$(run_apply rollback)" || fail "rollback of repeat enable failed: $out"
assert_live web-ok yes
out="$(run_apply rollback)" || fail "rollback of first enable failed: $out"
assert_live old-web no
[ ! -f "$sites/nodes.caddy" ] || fail "full rollback left nodes.caddy"
cmp -s "$sites/chat.caddy" "$sites_src/Caddyfile.initial" || fail "full rollback did not restore original chat.caddy"
pass "batched rollback restores original fragments incl. absent nodes.caddy"

out="$(run_apply rollback || true)"
echo "$out" | grep -q 'no verified snapshot available' || fail "expected no-snapshot rollback failure: $out"
assert_live old-web no
pass "rollback without verified snapshot fails safely"
stop_stack

# 2. Missing fragment and checksum mismatch never touch live files.
start_stack
out="$(SITE_B64_OVERRIDE='' run_apply enable || true)"
echo "$out" | grep -q 'were not transferred' || fail "missing fragment not rejected: $out"
assert_live old-web no
[ ! -d "$sites/.backup" ] || [ -z "$(find "$sites/.backup" -mindepth 1 -maxdepth 1 -type d)" ] || fail "missing fragment touched backups"
pass "missing fragment rejected before live changes"

out="$(SITE_SHA256_OVERRIDE='deadbeef' run_apply enable || true)"
echo "$out" | grep -q 'digest mismatch' || fail "checksum mismatch not rejected: $out"
assert_live old-web no
[ ! -f "$sites/nodes.caddy" ] || fail "checksum failure wrote nodes.caddy"
pass "digest mismatch rejected before live changes"
stop_stack

# 3. Validate failure rolls back the current batch.
start_stack
NODES_B64_OVERRIDE="$(b64 "$sites_src/Caddyfile.invalid-nodes")"
NODES_SHA256_OVERRIDE="$(sha "$sites_src/Caddyfile.invalid-nodes")"
out="$(NODES_B64_OVERRIDE="$NODES_B64_OVERRIDE" NODES_SHA256_OVERRIDE="$NODES_SHA256_OVERRIDE" run_apply enable || true)"
echo "$out" | grep -q 'caddy validate failed' || fail "validate failure not reported: $out"
echo "$out" | grep -q 'previous site fragments restored' || fail "validate failure did not restore: $out"
assert_live old-web no
cmp -s "$sites/chat.caddy" "$sites_src/Caddyfile.initial" || fail "validate failure left chat.caddy modified"
[ ! -f "$sites/nodes.caddy" ] || fail "validate failure left nodes.caddy"
[ -z "$(find "$sites/.backup" -maxdepth 2 -name verified 2>/dev/null)" ] || fail "failed batch marked verified"
pass "validate failure restores previous fragments and keeps Caddy serving"
unset NODES_B64_OVERRIDE NODES_SHA256_OVERRIDE
stop_stack

# 4. Transient reload failure restores previous fragments and recovers.
start_stack
touch "$tmp/fail-reload-once"
out="$(run_apply enable || true)"
echo "$out" | grep -q 'caddy reload failed' || fail "reload failure not reported: $out"
echo "$out" | grep -q 'previous site fragments restored' || fail "reload failure did not restore: $out"
assert_live old-web no
cmp -s "$sites/chat.caddy" "$sites_src/Caddyfile.initial" || fail "reload failure left chat.caddy modified"
[ ! -f "$sites/nodes.caddy" ] || fail "reload failure left nodes.caddy"
pass "transient reload failure restores previous fragments"
stop_stack

# 5. Persistent reload failure after restore raises explicit CRITICAL alarm.
start_stack
touch "$tmp/fail-reload-always"
out="$(run_apply enable || true)"
echo "$out" | grep -q 'CRITICAL' || fail "persistent reload failure missing CRITICAL alarm: $out"
cmp -s "$sites/chat.caddy" "$sites_src/Caddyfile.initial" || fail "persistent reload failure did not restore files"
pass "restore reload failure raises explicit CRITICAL alarm"
stop_stack

# 6. Tampered rollback snapshot is rejected before touching live files.
start_stack
out="$(run_apply enable)" || fail "enable failed in tamper case: $out"
snap="$(find "$sites/.backup" -mindepth 1 -maxdepth 1 -type d | sort | head -n1)"
echo "corrupted" >> "$snap/before/chat.caddy"
out="$(run_apply rollback || true)"
echo "$out" | grep -q 'failed integrity check' || fail "tampered snapshot not rejected: $out"
assert_live web-ok yes
pass "tampered rollback snapshot rejected without touching live files"
stop_stack

echo "all isolated relay-edge workflow checks passed"
