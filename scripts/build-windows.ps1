# Builds the release Windows binary and packages it into a versioned zip.
# Usage: powershell -NoProfile -File scripts/build-windows.ps1
$ErrorActionPreference = "Stop"
Set-Location (Split-Path $PSScriptRoot -Parent)

$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
cargo build --locked --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$outDir = "target/windows-pkg"
if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

Copy-Item "target/release/surge-pilot.exe" "$outDir/surge-pilot.exe"
Copy-Item "docs/windows-mihomo.md" "$outDir/README-Windows.md"
Copy-Item "assets/AppIcon.ico" "$outDir/AppIcon.ico"
Copy-Item "scripts/Install.cmd" "$outDir/Install.cmd"

$zipPath = "target/Surge-Pilot-$version-windows-x86_64.zip"
Compress-Archive -Path "$outDir/*" -DestinationPath $zipPath -Force
Write-Output $zipPath
