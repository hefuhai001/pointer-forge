param(
    [string]$Version = "0.1.0",
    [string]$Makensis = $env:MAKENSIS
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..\..")).Path
$Dist = Join-Path $Root "dist"
$Stage = Join-Path $Dist "windows\PointerForge-$Version-windows-x64"

if (-not $Makensis) {
    $candidates = @(
        "C:\Program Files (x86)\NSIS\makensis.exe",
        "C:\Program Files\NSIS\makensis.exe"
    )
    foreach ($candidate in $candidates) {
        if (Test-Path $candidate) { $Makensis = $candidate; break }
    }
    if (-not $Makensis) {
        $cmd = Get-Command makensis.exe -ErrorAction SilentlyContinue
        if ($cmd) { $Makensis = $cmd.Source }
    }
}
if (-not $Makensis -or -not (Test-Path $Makensis)) {
    throw "makensis.exe not found. Install NSIS or set MAKENSIS."
}

Push-Location $Root
try {
    cargo build --release -p pf-ui -p pf-cli
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
} finally {
    Pop-Location
}

New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item (Join-Path $Root "target\release\pointerforge.exe") $Stage -Force
Copy-Item (Join-Path $Root "target\release\pf.exe") $Stage -Force
Copy-Item (Join-Path $Root "README.md") $Stage -Force

$Zip = Join-Path $Dist "PointerForge-$Version-windows-x64-portable.zip"
if (Test-Path $Zip) { Remove-Item $Zip -Force }
Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $Zip -Force

$OutFile = Join-Path $Dist "PointerForge-$Version-windows-x64-setup.exe"
$Icon = Join-Path $Root "packaging\assets\pointerforge.ico"
$Nsi = Join-Path $PSScriptRoot "installer.nsi"
& $Makensis /V2 "/DAPP_VERSION=$Version" "/DSOURCE_DIR=$Stage" "/DOUT_FILE=$OutFile" "/DICON_FILE=$Icon" $Nsi
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }

Write-Host "Packaged:"
Get-Item $Zip, $OutFile | Select-Object FullName, Length
