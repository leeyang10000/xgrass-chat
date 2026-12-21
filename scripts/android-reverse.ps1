param([string]$Serial)
$ErrorActionPreference = 'Stop'

$adb = (Get-Command adb.exe -ErrorAction SilentlyContinue).Source
if (!$adb) {
    $adb = @($env:ANDROID_HOME, $env:ANDROID_SDK_ROOT, "$env:LOCALAPPDATA\Android\Sdk") |
        Where-Object { $_ } | ForEach-Object { Join-Path $_ 'platform-tools\adb.exe' } |
        Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (!$adb) { throw 'Android SDK platform-tools not found.' }
$devices = @(& $adb devices | ForEach-Object {
    if ($_ -match '^(emulator-\d+)\s+device$') { $Matches[1] }
})
if (!$Serial -and $devices.Count -eq 1) { $Serial = $devices[0] }
if ($Serial -notin $devices) { throw 'Select one running emulator with -Serial emulator-5554.' }

$harness = @(Get-Process -Name xgrass-harness -ErrorAction SilentlyContinue)
if (!$harness) { throw 'Start npm run tauri dev first.' }
$listeners = Get-NetTCPConnection -State Listen -LocalAddress 127.0.0.1 -OwningProcess $harness.Id
# The same process also owns internal listeners. Only accept the node API challenge.
$ports = @(foreach ($listener in $listeners) {
    $port = $listener.LocalPort
    $headers = curl.exe -q --noproxy '*' --max-time 2 -s -D - -o NUL "http://127.0.0.1:$port/api/meta"
    if ($LASTEXITCODE -eq 0 -and $headers -match '^HTTP/\S+ 401\b' -and
        $headers -match '^www-authenticate: Bearer realm="xgrass-harness"\s*$') { $port }
})
if ($ports.Count -ne 1) { throw 'Expected exactly one local HTTP Harness API. Check the desktop listening log.' }
$target = $ports[0]
& $adb -s $Serial reverse tcp:3000 "tcp:$target"
if ($LASTEXITCODE -ne 0) { throw 'adb reverse failed.' }
Write-Host "${Serial}:3000 -> 127.0.0.1:$target"
