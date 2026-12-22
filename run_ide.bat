@echo off
rem CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
rem Scope: propagate native exit codes; isolate environment; avoid persistent console changes.
setlocal enableextensions disabledelayedexpansion
chcp 65001 >nul
set "PYTHONUTF8=1"
set "PYTHONIOENCODING=utf-8"
cd /d "%~dp0" || exit /b 1

where pwsh.exe >nul 2>&1
if errorlevel 1 goto :fallback
pwsh.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0run_ide.ps1" %*
exit /b %ERRORLEVEL%

:fallback
set "PY=%~dp0.venv\Scripts\python.exe"
if exist "%PY%" goto :launch
where python.exe >nul 2>&1
if errorlevel 1 (
    echo [!] Python 3.11+ not found. Run tools\install.cmd first. 1>&2
    exit /b 1
)
set "PY=python.exe"

:launch
"%PY%" -c "import sys; sys.exit(sys.version_info < (3,11) or sys.maxsize <= 2**32)"
if errorlevel 1 (
    echo [!] Python 3.11+ ^(64-bit^) required. Run tools\install.cmd. 1>&2
    exit /b 1
)
"%PY%" -X utf8 "%~dp0main.py" %*
set "IDE_EXIT=%ERRORLEVEL%"
if not "%IDE_EXIT%"=="0" (
    echo [!] BlackChpok IDE exited with code %IDE_EXIT%. 1>&2
    if "%BLACKCHPOK_PAUSE_ON_ERROR%"=="1" pause
)
exit /b %IDE_EXIT%
