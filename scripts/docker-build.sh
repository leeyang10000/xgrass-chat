#!/usr/bin/env bash
# Build Server / Web / Admin / Harness images with this WSL distro's Docker Engine.
# Each image uses deploy/docker/Dockerfile.<name>.dockerignore so unrelated trees
# (Android, the other SPAs, docs) are not uploaded as build context.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
# shellcheck source=scripts/docker-engine.sh
. "$ROOT/scripts/docker-engine.sh"
xgrass_docker_reexec_if_windows "scripts/docker-build.sh" "$@"

IMAGE_PREFIX="${IMAGE_PREFIX:-xgrass-local}"
IMAGE_TAG="${IMAGE_TAG:-test}"

usage() {
  echo "usage: scripts/docker-build.sh <server|web|admin|harness|all> [...]" >&2
  exit 2
}

[[ "$#" -ge 1 ]] || usage

targets=()
for arg in "$@"; do
  case "$arg" in
    server|web|admin|harness) targets+=("$arg") ;;
    all) targets+=(server web admin) ;;
    *)
      echo "docker-build: unknown target '$arg'" >&2
      usage
      ;;
  esac
done
[[ "${#targets[@]}" -ge 1 ]] || usage
xgrass_docker_require_linux_engine

build_one() {
  local name="$1"
  local file tag
  case "$name" in
    server)
      file=deploy/docker/Dockerfile.server
      tag="${IMAGE_PREFIX}/xgrass-server:${IMAGE_TAG}"
      ;;
    web)
      file=deploy/docker/Dockerfile.web
      tag="${IMAGE_PREFIX}/xgrass-chat-web:${IMAGE_TAG}"
      ;;
    admin)
      file=deploy/docker/Dockerfile.admin
      tag="${IMAGE_PREFIX}/xgrass-chat-admin:${IMAGE_TAG}"
      ;;
    harness)
      file=deploy/docker/Dockerfile.harness
      tag="${IMAGE_PREFIX}/xgrass-harness:${IMAGE_TAG}"
      ;;
    *)
      echo "docker-build: unknown target '$name'" >&2
      usage
      ;;
  esac
  local ignorefile="${file}.dockerignore"
  [[ -f "$file" ]] || { echo "docker-build: missing $file" >&2; exit 1; }
  [[ -f "$ignorefile" ]] || { echo "docker-build: missing $ignorefile" >&2; exit 1; }
  local args=(
    buildx build
    --platform linux/amd64
    --load
    --provenance=false
    --sbom=false
    -f "$file"
    -t "$tag"
  )
  if docker buildx inspect default >/dev/null 2>&1; then
    args=(
      buildx build
      --builder default
      --platform linux/amd64
      --load
      --provenance=false
      --sbom=false
      -f "$file"
      -t "$tag"
    )
  fi
  if docker buildx build --help 2>&1 | grep -q -- '--ignorefile'; then
    args+=(--ignorefile "$ignorefile")
  fi
  args+=(.)
  echo "docker-build: $name -> $tag (context: $ignorefile)"
  docker "${args[@]}"
}

for name in "${targets[@]}"; do
  build_one "$name"
done
