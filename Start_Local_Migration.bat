@echo off
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0" || exit /b 1
call "%~dp0run_native_ide.bat" --migration-local
if errorlevel 1 (pause & exit /b 1)
