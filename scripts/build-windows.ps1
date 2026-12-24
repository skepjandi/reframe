# UNVERIFIED: written on macOS and never run on Windows. Release build of the Qt shell with MSVC.
# Needs Visual Studio Build Tools (x64), Rust's x86_64-pc-windows-msvc target and Qt 6.9 for MSVC 2022
# (`aqt install-qt windows desktop 6.9.3 win64_msvc2022_64`).
# Packaging (not scripted): windeployqt --qmldir crates\app\qml target\release\reframe-app.exe, then
# scripts/check-qt-licenses.sh --delete on the output folder (Git Bash), a `--selftest` run with
# QT_QPA_PLATFORM=offscreen, and a WiX/MSIX installer plus Authenticode signing.
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")
$qt = if ($env:QT_PREFIX) { $env:QT_PREFIX } else { "$HOME\Qt\$((Get-Content .qt-version).Trim())\msvc2022_64" }
$env:QMAKE = "$qt\bin\qmake.exe"
cargo build --release --locked -p reframe-app
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$env:QT_QPA_PLATFORM = "offscreen"; $env:QT_QUICK_BACKEND = "software"
& target\release\reframe-app.exe --selftest
if ($LASTEXITCODE -ne 0) { throw "selftest failed" }
Write-Output "build-windows: built target\release\reframe-app.exe (UNVERIFIED script)"
