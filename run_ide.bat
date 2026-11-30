@echo off
chcp 65001 >nul
cd /d "%~dp0"
".venv\Scripts\python.exe" "main.py" %*
if %ERRORLEVEL% NEQ 0 (
    echo.
    echo [!] BlackChpok IDE exited with code %ERRORLEVEL%.
    if exist "%~dp0diagnostic_report.log" type "%~dp0diagnostic_report.log"
    pause
)
