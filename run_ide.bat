@echo off
chcp 65001 >nul
set PYTHONUTF8=1
set PYTHONIOENCODING=utf-8
chcp 65001 >nul
cd /d "%~dp0"
".venv\Scripts\python.exe" "main.py" %*
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo [!] BlackChpok IDE exited with code %ERRORLEVEL%.
    if exist "%~dp0diagnostic_report.log" type "%~dp0diagnostic_report.log"
    pause
)
