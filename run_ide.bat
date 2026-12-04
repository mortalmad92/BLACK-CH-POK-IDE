@echo off
chcp 65001 >nul
set PYTHONUTF8=1
set PYTHONIOENCODING=utf-8
cd /d "%~dp0"

where pwsh.exe >nul 2>&1
if %ERRORLEVEL% EQU 0 (
    pwsh.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File "%~dp0run_ide.ps1" %*
    exit /b %ERRORLEVEL%
)

:: Резервний запуск, якщо PowerShell 7 не знайдено
reg add "HKCU\Console" /v "FaceName" /t REG_SZ /d "Consolas" /f >nul 2>&1
reg add "HKCU\Console" /v "FontFamily" /t REG_DWORD /d 54 /f >nul 2>&1
".venv\Scripts\python.exe" -X utf8 "main.py" %*
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo [!] BlackChpok IDE exited with code %ERRORLEVEL%.
    if exist "%~dp0diagnostic_report.log" type "%~dp0diagnostic_report.log"
    pause
)
