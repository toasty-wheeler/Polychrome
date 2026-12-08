# Builds Polychrome and assembles the program folder .\Polychrome\
#   Polychrome.exe
#   bridge\RzChromaSDK64.dll  (64-bit games)
#   bridge\RzChromaSDK.dll    (32-bit games)
#     (the same DLL also answers the Logitech LED SDK, LightFX and Corsair CUE SDK)
#   obs\polychrome-obs.lua    (OBS Studio script)
#   openrgb\                  (unmodified OpenRGB, GPL-2, run as a hidden SDK server)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
cargo build --release --workspace
if ($LASTEXITCODE) { exit $LASTEXITCODE }
rustup target add i686-pc-windows-msvc | Out-Null
cargo build --release -p chroma-shim --target i686-pc-windows-msvc
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$out = Join-Path $PSScriptRoot 'Polychrome'
New-Item -ItemType Directory -Force (Join-Path $out 'bridge') | Out-Null
Copy-Item target\release\Polychrome.exe $out -Force
Copy-Item target\release\RzChromaSDK64.dll (Join-Path $out 'bridge\RzChromaSDK64.dll') -Force
Copy-Item target\i686-pc-windows-msvc\release\RzChromaSDK64.dll (Join-Path $out 'bridge\RzChromaSDK.dll') -Force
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

# OpenRGB: pinned release, verified by hash, cached under target\.
$orgbUrl  = 'https://codeberg.org/OpenRGB/OpenRGB/releases/download/release_1.1/OpenRGB_1.1_Windows_64_8e16de2.zip'
$orgbHash = '63291726C6FC84EB479EF2EE752E97E1187F6CE9C49FD27EEE40DED588A8172A'
$zip = 'target\OpenRGB_1.1_Windows_64_8e16de2.zip'
if (-not (Test-Path $zip) -or (Get-FileHash $zip -Algorithm SHA256).Hash -ne $orgbHash) {
    Write-Host "Downloading OpenRGB 1.1..."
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
