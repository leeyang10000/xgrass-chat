# Build images inside the default WSL distro using that distro's Docker Engine.
param(
  [Parameter(ValueFromRemainingArguments = $true)]
  [string[]]$Targets
)

$ErrorActionPreference = "Stop"
$root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$distroArgs = @()
if ($env:XGRASS_WSL_DISTRO) {
  $distroArgs = @("-d", $env:XGRASS_WSL_DISTRO)
}

$linux = (wsl @distroArgs wslpath -a $root).Trim()
if (-not $linux) {
  throw "wslpath failed for $root"
}

$forward = @()
foreach ($name in @("IMAGE_PREFIX", "IMAGE_TAG", "XGRASS_WSL_DISTRO", "XGRASS_ALLOW_DOCKER_DESKTOP")) {
  $value = [Environment]::GetEnvironmentVariable($name)
  if ($value) {
    $escaped = $value.Replace("'", "'\''")
    $forward += "$name='$escaped'"
  }
}

$quoted = @()
foreach ($t in $Targets) {
  $escaped = $t.Replace("'", "'\''")
  $quoted += "'$escaped'"
}

$prefix = $forward -join " "
$argStr = $quoted -join " "
$cmd = "cd '$linux' && $prefix exec bash scripts/docker-build.sh $argStr"
wsl @distroArgs -e bash -lc $cmd
exit $LASTEXITCODE
