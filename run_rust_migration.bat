@echo off
setlocal enableextensions disabledelayedexpansion
cd /d "%~dp0" || exit /b 1
set "PY=%~dp0.venv\Scripts\python.exe"
if not exist "%PY%" set "PY=python.exe"
echo [Migration] Generate Rust candidate from actual Python and verify checked-in module
"%PY%" -X utf8 tools\rust_migration_engine.py blackchpok_ide\multiscale.py --function _paeth --output rust\generated_paeth.rs --verify
if errorlevel 1 exit /b 1
echo [Migration] Compile Rust modules
cargo +1.85.1 build --locked --offline --release
if errorlevel 1 exit /b 1
echo [Migration] Launch IDE with explicitly hashed local native artifact
powershell.exe -NoLogo -NoProfile -Command "$ErrorActionPreference='Stop'; $hash=(Get-FileHash '.\target\release\blackchpok_point_edit.dll' -Algorithm SHA256).Hash.ToLower(); & '.\run_ide.bat' --rust-point-edit $hash; exit $LASTEXITCODE"
exit /b %ERRORLEVEL%
