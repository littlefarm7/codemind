# Build CodeMind for Windows: portable ZIP and MSI installer.
# Needs: Rust (MSVC toolchain) and WiX Toolset v3 (candle.exe/light.exe on PATH,
# e.g. `choco install wixtoolset`). Run from any folder.
#
# Optional code signing (nothing is stored in the repository):
#   $env:WINDOWS_CERT_PFX  path to a .pfx certificate
#   $env:WINDOWS_CERT_PASSWORD
$ErrorActionPreference = "Stop"
$Root = Resolve-Path "$PSScriptRoot\..\.."
Set-Location $Root
$Version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches.Groups[1].Value
$Target = if ($env:CODEMIND_TARGET) { $env:CODEMIND_TARGET } else { "x86_64-pc-windows-msvc" }
$Arch = if ($Target -like "aarch64*") { "arm64" } else { "x64" }
$Out = Join-Path $Root "dist"
New-Item -ItemType Directory -Force -Path $Out | Out-Null

# Static C runtime: no Visual C++ Redistributable needed on the user's machine.
$env:RUSTFLAGS = "-C target-feature=+crt-static"
cargo build --release --locked --target $Target -p codemind-gui -p codemind-cli
$Bin = Join-Path $Root "target\$Target\release"

function Sign($file) {
  if ($env:WINDOWS_CERT_PFX) {
    signtool sign /f $env:WINDOWS_CERT_PFX /p $env:WINDOWS_CERT_PASSWORD /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 $file
  }
}
Sign "$Bin\codemind-gui.exe"
Sign "$Bin\codemind.exe"

# Portable ZIP
$Stage = Join-Path $Out "CodeMind-$Version-windows-$Arch"
Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Stage | Out-Null
Copy-Item "$Bin\codemind-gui.exe" "$Stage\CodeMind.exe"
New-Item -ItemType Directory -Force -Path "$Stage\bin" | Out-Null
# Windows ignores letter case: CodeMind.exe and codemind.exe cannot share a folder.
Copy-Item "$Bin\codemind.exe" "$Stage\bin\codemind.exe"
Copy-Item LICENSE, LICENSE-MIT, LICENSE-APACHE, README.md $Stage
$Zip = "$Stage.zip"
Remove-Item -Force $Zip -ErrorAction SilentlyContinue
Compress-Archive -Path "$Stage\*" -DestinationPath $Zip

# MSI
$Obj = Join-Path $Out "wixobj"
New-Item -ItemType Directory -Force -Path $Obj | Out-Null
candle -nologo -arch $Arch -ext WixUIExtension -dVersion="$Version" -dCargoTargetBinDir="$Bin" -out "$Obj\" packaging\windows\main.wxs
$Msi = Join-Path $Out "CodeMind-$Version-windows-$Arch.msi"
light -nologo -ext WixUIExtension -cultures:en-us -sice:ICE61 -out $Msi "$Obj\main.wixobj"
Sign $Msi
Write-Host "Criados: $Zip e $Msi"
