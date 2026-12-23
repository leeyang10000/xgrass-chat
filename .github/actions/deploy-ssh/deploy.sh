#!/usr/bin/env bash
set -euo pipefail

missing=()
for name in DEPLOY_HOST DEPLOY_USER DEPLOY_PASSWORD; do
  [[ -n "${!name:-}" ]] || missing+=("$name")
done
if ((${#missing[@]})); then
  echo "Missing deploy secret(s): ${missing[*]}" >&2
  exit 1
fi
[[ "$DEPLOY_HOST" =~ ^[a-zA-Z0-9:][a-zA-Z0-9.:-]*$ ]] || {
  echo "Invalid DEPLOY_HOST" >&2
  exit 1
}

umask 077
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
ssh-keyscan -T 10 "$DEPLOY_HOST" >"$tmp/keys" 2>"$tmp/scan.err" || true
grep -v '^#' "$tmp/keys" >"$tmp/host_keys" || true
[[ -s "$tmp/host_keys" ]] || {
  echo "ssh-keyscan failed for ${DEPLOY_HOST}" >&2
  cat "$tmp/scan.err" >&2 || true
  exit 1
}

fingerprint="${DEPLOY_FINGERPRINT:-}"
fingerprint="${fingerprint#SHA256:}"
if [[ -z "$fingerprint" ]]; then
  echo "::warning::DEPLOY_FINGERPRINT is empty; pinning scanned host keys for this run only. Set the production secret to the SHA256 host key (ssh-keyscan HOST | ssh-keygen -lf - -E sha256)."
  cp "$tmp/host_keys" "$tmp/known_hosts"
else
  while read -r host type key _; do
    actual="$(printf '%s %s\n' "$type" "$key" | ssh-keygen -lf - -E sha256 | awk '{print $2}')"
    actual="${actual#SHA256:}"
    if [[ "$actual" == "$fingerprint" ]]; then
      printf '%s %s %s\n' "$host" "$type" "$key" >"$tmp/known_hosts"
      break
    fi
  done <"$tmp/host_keys"
  [[ -s "$tmp/known_hosts" ]] || {
    echo "SSH host fingerprint mismatch" >&2
    exit 1
  }
fi

# OpenSSH invokes the helper without a terminal; never write the password to disk.
printf '%s\n' '#!/bin/sh' 'printf "%s\\n" "$DEPLOY_PASSWORD"' >"$tmp/askpass"
chmod 700 "$tmp/askpass"
export SSH_ASKPASS="$tmp/askpass" SSH_ASKPASS_REQUIRE=force DISPLAY=:0
remote() {
  ssh -F /dev/null -T -o ConnectTimeout=15 -o StrictHostKeyChecking=yes \
    -o "UserKnownHostsFile=\"$tmp/known_hosts\"" -o GlobalKnownHostsFile=/dev/null \
    -o PreferredAuthentications=password -o NumberOfPasswordPrompts=1 \
    -l "$DEPLOY_USER" "$DEPLOY_HOST" "$@"
}

if [[ "${STAGE_TEMPLATES:-}" == true ]]; then
  tar -C deploy/docker -cf - compose.control.yaml compose.acr.yaml env.control.example \
    env.node.example compose.node.yaml compose.node.lan.yaml |
    remote 'mkdir -p /root/xgrass-chat/.deploy-staging && tar -xf - -C /root/xgrass-chat/.deploy-staging'
fi

IFS=, read -ra names <<<"$REMOTE_VARS"
{
  for name in "${names[@]}"; do
    [[ "$name" =~ ^[A-Z_][A-Z0-9_]*$ ]] || exit 1
    printf 'export %s=%q\n' "$name" "${!name}"
  done
  printf '%s\n' "${REMOTE_SCRIPT//$'\r'/}"
} | remote 'bash -se'
