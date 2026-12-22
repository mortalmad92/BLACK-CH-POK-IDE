@echo off
setlocal enableextensions disabledelayedexpansion
cd /d "%~dp0..\" || exit /b 1
if "%~1"=="" goto :overnight
set "PY=%~dp0..\.venv\Scripts\python.exe"
if not exist "%PY%" set "PY=python.exe"
echo [Migration] Close the IDE first so its GPU model is not loaded twice.
"%PY%" -X utf8 -m tools.rust_migration_nightly %*
exit /b %ERRORLEVEL%

:overnight
call "%~dp0run_rust_migration.cmd" --self-migrate
exit /b %ERRORLEVEL%
