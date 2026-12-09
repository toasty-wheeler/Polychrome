# Builds Polychrome and assembles the program folder .\Polychrome\
#   Polychrome.exe
#   bridge\RzChromaSDK64.dll  (64-bit games)
#   bridge\RzChromaSDK.dll    (32-bit games)
#     (the same DLL also answers the Logitech LED SDK, LightFX and Corsair CUE SDK)
#   bridge\iCUESDK.x64_2019.dll, bridge\iCUESDK_2019.dll  (iCUE SDK 4 games, 64/32-bit)
#   obs\polychrome-obs.lua    (OBS Studio script)
#   openrgb\                  (unmodified OpenRGB, GPL-2, run as a hidden SDK server)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
cargo build --release --workspace
if ($LASTEXITCODE) { exit $LASTEXITCODE }
rustup target add i686-pc-windows-msvc | Out-Null
cargo build --release -p chroma-shim --target i686-pc-windows-msvc
if ($LASTEXITCODE) { exit $LASTEXITCODE }
# iCUE SDK 4 reuses SDK 3's function names, so its bridge is a separate build.
$icue = 'target\icue4'
cargo build --release -p chroma-shim --features icue4 --target-dir $icue
if ($LASTEXITCODE) { exit $LASTEXITCODE }
cargo build --release -p chroma-shim --features icue4 --target-dir $icue --target i686-pc-windows-msvc
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$out = Join-Path $PSScriptRoot 'Polychrome'
New-Item -ItemType Directory -Force (Join-Path $out 'bridge') | Out-Null
Copy-Item target\release\Polychrome.exe $out -Force
Copy-Item target\release\RzChromaSDK64.dll (Join-Path $out 'bridge\RzChromaSDK64.dll') -Force
Copy-Item target\i686-pc-windows-msvc\release\RzChromaSDK64.dll (Join-Path $out 'bridge\RzChromaSDK.dll') -Force
Copy-Item "$icue\release\RzChromaSDK64.dll" (Join-Path $out 'bridge\iCUESDK.x64_2019.dll') -Force
Copy-Item "$icue\i686-pc-windows-msvc\release\RzChromaSDK64.dll" (Join-Path $out 'bridge\iCUESDK_2019.dll') -Force
Copy-Item README.md, LICENSE $out -Force -ErrorAction SilentlyContinue
# OBS Studio script (the user adds it in OBS; see the Games tab).
New-Item -ItemType Directory -Force (Join-Path $out 'obs') | Out-Null
Copy-Item tools\obs\polychrome-obs.lua (Join-Path $out 'obs\polychrome-obs.lua') -Force

# Sensor helper (fans and temperatures; LibreHardwareMonitor, MPL-2.0). Needs the .NET SDK.
if (Get-Command dotnet -ErrorAction SilentlyContinue) {
    Get-Process PolychromeSensors -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    cmd /c 'schtasks /end /tn Polychrome\Sensors >nul 2>&1'
    Start-Sleep -Milliseconds 500
    dotnet publish sensor-host -c Release -o (Join-Path $out 'sensors') --nologo -v q
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    Copy-Item third_party\LibreHardwareMonitor\* (Join-Path $out 'sensors') -Force
} else {
    Write-Warning "dotnet not found: the sensor helper (fans and temperatures) is left out"
}

# OpenRGB: a pinned development build (master 86938c5, 7 Dec 2026; source at
# https://codeberg.org/OpenRGB/OpenRGB/src/commit/86938c51c4fded54c4dcb713f0a607dde1411364),
# verified by hash and cached under target\. OpenRGB's CI keeps the build until
# 6 Jan 2027; after that, keep the cached zip or pin a newer build and rerun
# tools\openrgb-catalogue\gen.pl and tools\openrgb-detectors\gen.pl on its source.
$orgbUrl  = 'https://gitlab.com/api/v4/projects/10582521/jobs/18728953764/artifacts'
$orgbHash = '79B36744C86667F25502B5A663E1BD52B5D89E940798EC6F836D37BA332FC7CC'
$zip = 'target\OpenRGB_master_86938c5_Windows_64.zip'
if (-not (Test-Path $zip) -or (Get-FileHash $zip -Algorithm SHA256).Hash -ne $orgbHash) {
    Write-Host "Downloading OpenRGB (master 86938c5)..."
    Invoke-WebRequest $orgbUrl -OutFile $zip -UseBasicParsing
}
if ((Get-FileHash $zip -Algorithm SHA256).Hash -ne $orgbHash) {
    Remove-Item $zip
    throw "OpenRGB download does not match the expected SHA-256"
}
$tmp = 'target\openrgb-unpack'
if (Test-Path $tmp) { Remove-Item $tmp -Recurse -Force }
Expand-Archive $zip $tmp
$orgbOut = Join-Path $out 'openrgb'
if (Test-Path $orgbOut) { Remove-Item $orgbOut -Recurse -Force }
Copy-Item (Join-Path $tmp 'OpenRGB Windows 64-bit') $orgbOut -Recurse
Copy-Item third_party\OpenRGB\LICENSE, third_party\OpenRGB\README.md $orgbOut -Force
Remove-Item $tmp -Recurse -Force
Write-Host "Packaged to $out"
