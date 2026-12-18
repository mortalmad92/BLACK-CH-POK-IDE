@echo off
setlocal EnableExtensions DisableDelayedExpansion
title BLACK CHPOK Light Node - standalone
cd /d "%~dp0" || exit /b 1
set "PYTHONPATH="
set "PYTHONHOME="
set "VENV_PY=%~dp0.venv\Scripts\python.exe"
set "MODE=%~1"
if not "%MODE%"=="" if /i not "%MODE%"=="--setup" if /i not "%MODE%"=="--check" if /i not "%MODE%"=="--status" if /i not "%MODE%"=="--wallet" if /i not "%MODE%"=="--gui" if /i not "%MODE%"=="--headless" goto :usage
if not "%~2"=="" goto :usage
if exist "%VENV_PY%" goto :ready
if exist "%~dp0.venv" goto :broken
if /i "%MODE%"=="--check" goto :missing
if /i "%MODE%"=="--status" goto :missing
if /i "%MODE%"=="--setup" goto :find_python
echo First run: create a separate Python environment and install cryptography.
echo No IDE, GPU, CUDA, AI models or administrator rights are required.
echo Internet is needed for the initial dependency installation.
choice /c YN /n /m "Install the standalone dependency now? [Y/N] "
if errorlevel 2 exit /b 1
if not errorlevel 1 exit /b 1

:find_python
python -I -c "import sys; sys.exit(0 if sys.version_info >= (3,10) else 1)" >nul 2>&1
if not errorlevel 1 goto :create_python
py -3 -I -c "import sys; sys.exit(0 if sys.version_info >= (3,10) else 1)" >nul 2>&1
if errorlevel 1 goto :missing_python
py -3 -I -m venv "%~dp0.venv"
goto :created

:create_python
python -I -m venv "%~dp0.venv"

:created
if errorlevel 1 goto :broken
if not exist "%VENV_PY%" goto :broken
goto :install

:ready
"%VENV_PY%" -I -c "import sys; sys.exit(0 if sys.version_info >= (3,10) else 1)" >nul 2>&1
if errorlevel 1 goto :broken
if /i "%MODE%"=="--setup" goto :install
"%VENV_PY%" -I "%~dp0launch_light_node.py" --check >nul 2>&1
if not errorlevel 1 goto :run
if /i "%MODE%"=="--check" goto :dependency_error
if /i "%MODE%"=="--status" goto :dependency_error
echo The private environment needs its standalone dependency.
choice /c YN /n /m "Install cryptography now? [Y/N] "
if errorlevel 2 exit /b 1
if not errorlevel 1 exit /b 1

:install
"%VENV_PY%" -I -m pip --isolated --disable-pip-version-check install --only-binary=:all: --index-url https://pypi.org/simple -r "%~dp0requirements.txt"
if errorlevel 1 goto :dependency_error
"%VENV_PY%" -I "%~dp0launch_light_node.py" --check
if errorlevel 1 goto :dependency_error
if /i "%MODE%"=="--setup" exit /b 0

:run
if /i "%MODE%"=="--check" goto :check
if /i "%MODE%"=="--status" goto :status
if /i "%MODE%"=="--wallet" goto :wallet
if /i "%MODE%"=="--gui" goto :gui
echo BLACK CHPOK Light Node - local reachability prototype
echo CPU-only. Local loopback by default. Rewards and transfers are disabled.
echo Press Ctrl+C to stop.
"%VENV_PY%" -I "%~dp0launch_light_node.py" start
set "NODE_EXIT=%ERRORLEVEL%"
if not "%NODE_EXIT%"=="0" echo [!] Node refused to start. Check the private profile and port availability.
if not "%NODE_EXIT%"=="0" pause
exit /b %NODE_EXIT%

:gui
"%VENV_PY%" -I "%~dp0launch_light_node.py" gui
exit /b %ERRORLEVEL%

:wallet
"%VENV_PY%" -I "%~dp0launch_light_node.py" wallet
exit /b %ERRORLEVEL%

:check
"%VENV_PY%" -I "%~dp0launch_light_node.py" --check
exit /b %ERRORLEVEL%

:status
"%VENV_PY%" -I "%~dp0launch_light_node.py" status --check-lease
exit /b %ERRORLEVEL%

:missing
echo [!] Local environment missing. Run start_light_node.bat --setup first.
exit /b 2

:missing_python
echo [!] Install a supported Python 3.10+ from https://www.python.org/downloads/windows/
echo [!] Then launch this batch file again.
if "%MODE%"=="" pause
exit /b 2

:broken
echo [!] Local .venv is incomplete or belongs to another PC.
echo [!] Rename or remove ONLY .venv manually, then run --setup.
echo [!] Do not delete your separate Light Node user profile or service key.
if "%MODE%"=="" pause
exit /b 2

:dependency_error
echo [!] Standalone cryptography dependency unavailable. Run --setup.
echo [!] A compatible binary wheel is required; no compiler fallback.
if "%MODE%"=="" pause
exit /b 2

:usage
echo Usage: start_light_node.bat [--setup ^| --check ^| --status ^| --wallet ^| --gui ^| --headless]
exit /b 2
