# Build the Windows release artifacts from an existing `cargo build --release`.
#
#   .\installer\package.ps1 -Version 0.1.0
#
# Produces in target\dist:
#   ChillMic-<version>-setup.exe          (Inno Setup installer)
#   ChillMic-<version>-windows-x64.zip    (portable)
#   SHA256SUMS.txt
param(
    [Parameter(Mandatory = $true)][string]$Version
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$release = Join-Path $root 'target\release'
$dist = Join-Path $root 'target\dist'

foreach ($exe in 'chillmic-app.exe', 'chillmic.exe') {
    if (-not (Test-Path (Join-Path $release $exe))) {
        throw "Missing $exe. Run 'cargo build --release' first."
    }
}

$iscc = (Get-Command iscc -ErrorAction SilentlyContinue).Source
if (-not $iscc) {
    $iscc = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $iscc) { throw 'Inno Setup 6 (ISCC.exe) not found.' }

if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force $dist | Out-Null

# Installer
& $iscc /Q "/DAppVersion=$Version" (Join-Path $PSScriptRoot 'chillmic.iss')
if ($LASTEXITCODE -ne 0) { throw "ISCC failed with exit code $LASTEXITCODE" }
Move-Item (Join-Path $root "target\installer\ChillMic-$Version-setup.exe") $dist

# Portable zip
$stage = Join-Path $root "target\stage\ChillMic-$Version"
if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item (Join-Path $release 'chillmic-app.exe'), (Join-Path $release 'chillmic.exe') $stage
Copy-Item (Join-Path $root 'README.md'), (Join-Path $root 'LICENSE-MIT'), (Join-Path $root 'LICENSE-APACHE') $stage
Compress-Archive -Path $stage -DestinationPath (Join-Path $dist "ChillMic-$Version-windows-x64.zip")

# Checksums
Get-ChildItem $dist -File | Sort-Object Name | ForEach-Object {
    '{0}  {1}' -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content -Encoding ascii (Join-Path $dist 'SHA256SUMS.txt')

Get-ChildItem $dist | Format-Table Name, Length -AutoSize
