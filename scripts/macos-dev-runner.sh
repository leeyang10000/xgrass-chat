#!/bin/sh
# Cargo target runner for macOS `tauri dev`.
#
# Signs the workspace debug artifact `xgrass-chat` with a stable Apple
# Development identity and identifier `com.xgrass.chat` when one is available.
# If no valid development identity exists, warns and starts unsigned so local
# `tauri dev` still runs. Anything else is passed through untouched.

set -u

if [ "${XGRASS_MACOS_DEV_SIGN:-}" != "1" ]; then
  exec "$@"
fi

if [ "$#" -eq 0 ]; then
  exit 1
fi

OS_NAME=$(uname -s 2>/dev/null || echo unknown)
if [ "$OS_NAME" != "Darwin" ]; then
  exec "$@"
fi

BIN=$1
BIN_NAME=$(basename "$BIN")
if [ "$BIN_NAME" != "xgrass-chat" ]; then
  exec "$@"
fi

SCRIPT_DIR=$(CDPATH= cd -P "$(dirname "$0")" 2>/dev/null && pwd -P) || exit 1
ROOT_DIR=$(CDPATH= cd -P "$SCRIPT_DIR/.." 2>/dev/null && pwd -P) || exit 1

TARGET_ROOT=${CARGO_TARGET_DIR:-"$ROOT_DIR/target"}
case "$TARGET_ROOT" in
  /*) ;;
  *) TARGET_ROOT="$ROOT_DIR/$TARGET_ROOT" ;;
esac
if [ -d "$TARGET_ROOT" ]; then
  TARGET_ROOT=$(CDPATH= cd -P "$TARGET_ROOT" 2>/dev/null && pwd -P) || exit 1
fi

case "$BIN" in
  /*) ;;
  *) BIN="$PWD/$BIN" ;;
esac
BIN_DIR=$(CDPATH= cd -P "$(dirname "$BIN")" 2>/dev/null && pwd -P) || exec "$@"

case "$BIN_DIR" in
  "$TARGET_ROOT/debug"|"$TARGET_ROOT"/*/debug) ;;
  *) exec "$@" ;;
esac

fail() {
  echo "[macos-dev-runner] $*" >&2
  exit 1
}

warn_unsigned() {
  echo "[macos-dev-runner] 未找到可用的 Apple Development 身份，将使用临时签名启动；重新编译后钥匙串可能再次要求授权。" >&2
  exec "$@"
}

if ! IDENTITIES_RAW=$(security find-identity -v -p codesigning 2>/dev/null); then
  warn_unsigned "$@"
fi

DEV_IDENTITIES=$(printf '%s\n' "$IDENTITIES_RAW" | awk -F'"' '
  /^[[:space:]]*[0-9]+\)[[:space:]]+[0-9A-Fa-f]+[[:space:]]+"/ {
    split($1, parts, " ");
    hash = parts[length(parts)];
    name = $2;
    if (length(hash) >= 40 && (name ~ /Apple Development/ || name ~ /Mac Developer/)) {
      print hash "\t" name;
    }
  }
')

COUNT=$(printf '%s\n' "$DEV_IDENTITIES" | awk 'NF { count += 1 } END { print count + 0 }')

if [ "$COUNT" -eq 0 ]; then
  warn_unsigned "$@"
fi

WANT=${XGRASS_DEV_SIGN_IDENTITY:-}
SELECTED=""
if [ -n "$WANT" ]; then
  if SELECTED=$(printf '%s\n' "$DEV_IDENTITIES" | XGRASS_WANT="$WANT" awk -F'\t' '
    BEGIN { found = 0; selected = "" }
    {
      if (tolower($1) == tolower(ENVIRON["XGRASS_WANT"]) || $2 == ENVIRON["XGRASS_WANT"]) {
        found += 1;
        selected = $0;
      }
    }
    END {
      if (found == 1) {
        print selected;
        exit 0;
      }
      exit 1;
    }
  '); then
    :
  else
    fail "XGRASS_DEV_SIGN_IDENTITY 未匹配到唯一的 Apple Development 身份。请检查环境变量中的证书名称或 SHA-1。"
  fi
else
  if [ "$COUNT" -gt 1 ]; then
    printf '%s\n' "$DEV_IDENTITIES" | awk -F'\t' '{ print "  - " $2 " (" $1 ")" }' >&2
    fail "检测到多个 Apple Development 身份。请设置 XGRASS_DEV_SIGN_IDENTITY 明确指定证书名称或 SHA-1。"
  fi
  SELECTED=$DEV_IDENTITIES
fi

IDENTITY_HASH=$(printf '%s\n' "$SELECTED" | cut -f1)
IDENTITY_NAME=$(printf '%s\n' "$SELECTED" | cut -f2-)
if [ -z "$IDENTITY_HASH" ] || [ -z "$IDENTITY_NAME" ]; then
  fail "无法解析选中的签名身份。"
fi

if ! codesign --force --timestamp=none --sign "$IDENTITY_HASH" --identifier com.xgrass.chat "$BIN"; then
  fail "使用 Apple Development 身份签名 $BIN 失败。请确认证书未过期且私钥已解锁；不会回退到临时签名。"
fi

if ! codesign --verify --strict "$BIN"; then
  fail "签名后 codesign --verify --strict 校验失败，已停止启动。"
fi

echo "[macos-dev-runner] signed $BIN_NAME identifier=com.xgrass.chat identity=$IDENTITY_NAME" >&2

exec "$@"
