@echo off
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0" || exit /b 1
rem Install into the current user only. No auto-start or admin elevation.
if exist "%~dp0.venv\Scripts\python.exe" goto setup
python -I -c "import sys; sys.exit(0 if sys.version_info >= (3,10) else 1)" >nul 2>&1
if not errorlevel 1 goto setup
py -3 -I -c "import sys; sys.exit(0 if sys.version_info >= (3,10) else 1)" >nul 2>&1
if not errorlevel 1 goto setup
where winget >nul 2>&1
if errorlevel 1 goto missing
choice /c YN /n /m "Install official Python 3.12 for this user using winget? [Y/N] "
if errorlevel 2 exit /b 1
if not errorlevel 1 exit /b 1
winget install --id Python.Python.3.12 --exact --source winget --scope user
if errorlevel 1 goto missing
if exist "%LOCALAPPDATA%\Programs\Python\Python312\python.exe" set "PATH=%LOCALAPPDATA%\Programs\Python\Python312;%PATH%"
:setup
call "%~dp0start_light_node.bat" --setup
if errorlevel 1 exit /b 2
echo Installation complete. Use start_gui.bat or start_headless.bat.
exit /b 0
:missing
echo Python 3.10+ required. Install from python.org, then retry.
exit /b 2
