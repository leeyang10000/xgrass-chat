# Shared helpers for local Docker scripts.
# Expects ROOT to be the repository root. Sourced, not executed.

xgrass_docker_die() { echo "docker-engine: $*" >&2; exit 1; }

xgrass_docker_reexec_if_windows() {
  local script="$1"
  shift
  case "$(uname -s 2>/dev/null || echo unknown)" in
    MINGW*|MSYS*|CYGWIN*) ;;
    *) return 0 ;;
  esac
  command -v wsl >/dev/null 2>&1 || xgrass_docker_die "run from WSL, or install Windows WSL so this script can re-exec"
  local win linux
  local distro_args=()
  if [[ -n "${XGRASS_WSL_DISTRO:-}" ]]; then
    distro_args=(-d "$XGRASS_WSL_DISTRO")
  fi
  if command -v cygpath >/dev/null 2>&1; then
    win="$(cygpath -w "$ROOT")"
  else
    win="$ROOT"
  fi
  linux="$(wsl "${distro_args[@]}" wslpath -a "$win" | tr -d '\r')"
  [[ -n "$linux" ]] || xgrass_docker_die "wslpath failed for $win"
  local env_prefix="" k
  for k in IMAGE_PREFIX IMAGE_TAG CADDY_IMAGE MYSQL_IMAGE XGRASS_WSL_DISTRO XGRASS_ALLOW_DOCKER_DESKTOP; do
    if [[ -n "${!k:-}" ]]; then
      env_prefix+="$(printf '%q=%q ' "$k" "${!k}")"
    fi
  done
  local quoted="" a
  for a in "$@"; do
    quoted+=" $(printf '%q' "$a")"
  done
  echo "docker-engine: re-exec in WSL at $linux (distro docker-ce, not Docker Desktop)" >&2
  exec wsl "${distro_args[@]}" -e bash -lc "cd $(printf '%q' "$linux") && ${env_prefix}exec bash $(printf '%q' "$script")${quoted}"
}

xgrass_docker_require_linux_engine() {
  command -v docker >/dev/null 2>&1 || xgrass_docker_die "docker CLI not found"
  docker info >/dev/null 2>&1 || xgrass_docker_die "Docker daemon is unavailable"
  local in_wsl=0
  if [[ -n "${WSL_DISTRO_NAME:-}" ]] || [[ -f /proc/sys/fs/binfmt_misc/WSLInterop ]]; then
    in_wsl=1
  elif grep -qi microsoft /proc/version 2>/dev/null; then
    in_wsl=1
  fi
  [[ "$in_wsl" -eq 1 ]] || return 0
  local bin resolved os cwd desktop=0
  bin="$(command -v docker)"
  resolved="$(readlink -f "$bin" 2>/dev/null || echo "$bin")"
  case "$bin" in *.exe|/mnt/[a-z]/*) desktop=1 ;; esac
  case "$resolved" in /mnt/wsl/docker-desktop/*|/mnt/[a-z]/*|*.exe) desktop=1 ;; esac
  os="$(docker info --format '{{.OperatingSystem}}' 2>/dev/null || true)"
  if [[ "$os" == *"Docker Desktop"* ]]; then
    desktop=1
  fi
  if [[ "$desktop" -eq 1 ]]; then
    if [[ "${XGRASS_ALLOW_DOCKER_DESKTOP:-}" == "1" ]]; then
      echo "docker-engine: warning: using Docker Desktop ($resolved); prefer docker-ce in this WSL distro" >&2
    else
      xgrass_docker_die "docker is Docker Desktop ($resolved). Install docker-ce in this WSL distro, disable Desktop WSL integration, then sudo service docker start. Temporary override: XGRASS_ALLOW_DOCKER_DESKTOP=1"
    fi
  fi
  cwd="$(pwd)"
  case "$cwd" in
    /mnt/[a-z]/*)
      echo "docker-engine: warning: repo is on Windows filesystem ($cwd); a clone under \$HOME in WSL is faster" >&2
      ;;
  esac
}
