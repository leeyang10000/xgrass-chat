#!/bin/sh
# Fail closed when the FRP control plane is started without its local secrets.
set -eu

case "${1:-}" in
  -v|--version|verify)
    exec /usr/local/bin/frps "$@"
    ;;
esac

if [ -z "${XGRASS_FRPS_AUTH_TOKEN:-}" ]; then
  echo "frps: XGRASS_FRPS_AUTH_TOKEN is required (refusing empty transport token)" >&2
  exit 1
fi
if [ -z "${XGRASS_FRPS_TLS_CERT_FILE:-}" ] || [ ! -s "${XGRASS_FRPS_TLS_CERT_FILE}" ]; then
  echo "frps: XGRASS_FRPS_TLS_CERT_FILE is missing or unreadable" >&2
  exit 1
fi
if [ -z "${XGRASS_FRPS_TLS_KEY_FILE:-}" ] || [ ! -s "${XGRASS_FRPS_TLS_KEY_FILE}" ]; then
  echo "frps: XGRASS_FRPS_TLS_KEY_FILE is missing or unreadable" >&2
  exit 1
fi
exec /usr/local/bin/frps "$@"
