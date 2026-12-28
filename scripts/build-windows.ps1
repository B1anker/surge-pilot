# Builds the release Windows binary and packages both:
#   1. Surge-Pilot-Setup-<version>.exe  (native Inno Setup Chinese wizard, pick install path)
#   2. Surge-Pilot-<version>-windows-x86_64.zip (portable zip, also used by in-app auto-update)
# Usage: powershell -NoProfile -File scripts/build-windows.ps1
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
cargo build --locked --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

# Portable zip
$outDir = "target/windows-pkg"
if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
Copy-Item "target/release/surge-pilot.exe" "$outDir/surge-pilot.exe"
Copy-Item "docs/windows-mihomo.md" "$outDir/README-Windows.md"
Copy-Item "assets/AppIcon.ico" "$outDir/AppIcon.ico"

$zipPath = "target/Surge-Pilot-$version-windows-x86_64.zip"
Compress-Archive -Path "$outDir/*" -DestinationPath $zipPath -Force

# Native installer wizard (Inno Setup 6)
$stageDir = "target/installer-stage"
if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
Copy-Item "target/release/surge-pilot.exe" "$stageDir/surge-pilot.exe"
Copy-Item "docs/windows-mihomo.md" "$stageDir/README-Windows.md"

$isccCandidates = @(
  $env:ISCC_PATH,
  "C:\Program Files (x86)\Inno Setup 6\ISCC.exe",
  "C:\Program Files\Inno Setup 6\ISCC.exe",
  "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
) | Where-Object { $_ -and (Test-Path $_) }
if (-not $isccCandidates) { throw "Inno Setup 6 (ISCC.exe) not found. Install with: winget install JRSoftware.InnoSetup" }
$iscc = @($isccCandidates)[0]

& $iscc "/DAppVersion=$version" "installer\SurgePilot.iss"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$setupPath = "target/Surge-Pilot-Setup-$version.exe"
Write-Output $zipPath
Write-Output $setupPath
