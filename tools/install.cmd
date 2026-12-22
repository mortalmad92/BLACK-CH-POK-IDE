@echo off
setlocal enableextensions disabledelayedexpansion
chcp 65001 >nul
cd /d "%~dp0..\" || exit /b 1
where python.exe >nul 2>&1
if errorlevel 1 goto :launcher
python.exe -c "import sys; sys.exit(sys.version_info < (3,11) or sys.maxsize <= 2**32)" >nul 2>&1
if errorlevel 1 goto :launcher
python.exe "%~dp0..\tools\install_ide.py" %*
goto :done
:launcher
where py.exe >nul 2>&1
if errorlevel 1 goto :missing
py -3 -c "import sys; sys.exit(sys.version_info < (3,11) or sys.maxsize <= 2**32)" >nul 2>&1
if errorlevel 1 goto :missing
py -3 "%~dp0..\tools\install_ide.py" %*
goto :done
:missing
echo [!] Python 3.11+ with Tcl/Tk is required. 1>&2
exit /b 1
:done
set "INSTALL_EXIT=%ERRORLEVEL%"
if "%BLACKCHPOK_PAUSE_ON_ERROR%"=="1" if not "%INSTALL_EXIT%"=="0" pause
exit /b %INSTALL_EXIT%
