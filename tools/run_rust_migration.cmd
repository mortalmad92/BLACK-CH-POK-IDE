@echo off
setlocal enableextensions disabledelayedexpansion
cd /d "%~dp0..\" || exit /b 1
set "PY=%~dp0..\.venv\Scripts\python.exe"
if not exist "%PY%" set "PY=python.exe"
if /i "%~1"=="--native" goto :native
if /i "%~1"=="--pyo3" goto :pyo3
:ctypes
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
"%PY%" -X utf8 tools\rust_migration_engine.py blackchpok_ide\multiscale.py --function _paeth --output rust\blackchpok_generated_paeth.rs --verify
if errorlevel 1 exit /b 1
echo [Migration] Compile Rust modules
cargo +1.85.1 build --locked --offline --release %FORMULAS%
if errorlevel 1 exit /b 1
echo [Migration] Launch IDE with explicitly hashed local native artifact
powershell.exe -NoLogo -NoProfile -Command "$ErrorActionPreference='Stop'; $hash=[BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes('.\target\release\blackchpok_point_edit.dll'))).Replace('-','').ToLowerInvariant(); & '.\run_ide.bat' --rust-point-edit $hash %OVERNIGHT%; exit $LASTEXITCODE"
exit /b %ERRORLEVEL%


:pyo3
if not "%~3"=="" exit /b 2
if not "%~2"=="" if /i not "%~2"=="--overnight" exit /b 2
if /i "%~2"=="--overnight" goto :pyo3_overnight
"%PY%" -X utf8 -c "import runpy; raise SystemExit(runpy.run_path('tests/test_point_edit.py')['launch_windows_pyo3_session']())"
if "%ERRORLEVEL%"=="3" goto :ctypes
exit /b %ERRORLEVEL%

:pyo3_overnight
"%PY%" -X utf8 -c "import runpy; raise SystemExit(runpy.run_path('tests/test_point_edit.py')['launch_windows_pyo3_session'](overnight=True))"
if not "%ERRORLEVEL%"=="3" exit /b %ERRORLEVEL%
call "%~f0" --overnight
exit /b %ERRORLEVEL%

:native
rem Explicit native launcher. Legacy entry points stay intact for reference.
if not "%~2"=="" exit /b 2
cargo build --release --locked --offline --bin blackchpok-migration
if errorlevel 1 exit /b 1
cargo build --release --locked --manifest-path rust\native_menu\Cargo.toml
if errorlevel 1 exit /b 1
call "%~dp0..\run_native_ide.bat"
exit /b %ERRORLEVEL%
