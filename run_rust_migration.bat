@echo off
setlocal enableextensions disabledelayedexpansion
cd /d "%~dp0" || exit /b 1
set "PY=%~dp0.venv\Scripts\python.exe"
if not exist "%PY%" set "PY=python.exe"
set "FORMULAS="
set "OVERNIGHT="
if /i "%~1"=="--overnight" set "OVERNIGHT=--overnight-migration"
if /i "%~1"=="--self-migrate" (
    set "OVERNIGHT=--overnight-migration"
    "%PY%" -X utf8 -m tools.rust_migration_nightly --self-migrate
    if errorlevel 2 exit /b 2
    if errorlevel 1 (
        echo [Migration] Formula check failed. Keeping Python formulas and continuing staging.
    ) else (
        set "FORMULAS=--features local-formulas"
    )
)
echo [Migration] Generate Rust candidate from actual Python and verify checked-in module
"%PY%" -X utf8 tools\rust_migration_engine.py blackchpok_ide\multiscale.py --function _paeth --output rust\generated_paeth.rs --verify
if errorlevel 1 exit /b 1
echo [Migration] Compile Rust modules
cargo +1.85.1 build --locked --offline --release %FORMULAS%
if errorlevel 1 exit /b 1
echo [Migration] Launch IDE with explicitly hashed local native artifact
powershell.exe -NoLogo -NoProfile -Command "$ErrorActionPreference='Stop'; $hash=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes('.\target\release\blackchpok_point_edit.dll'))).Replace('-','').ToLowerInvariant(); & '.\run_ide.bat' --rust-point-edit $hash %OVERNIGHT%; exit $LASTEXITCODE"
exit /b %ERRORLEVEL%
