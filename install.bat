@echo off
rem CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
rem Scope: preserve valid venv, check interpreter and creation errors, correct build path.
setlocal enableextensions
chcp 65001 >nul
cd /d "%~dp0" || exit /b 1

echo ============================================
echo   BlackChpok AI - встановлення
echo ============================================
echo.

if exist ".venv\Scripts\python.exe" goto :check_python
where py >nul 2>nul
if errorlevel 1 (
  python -m venv .venv
) else (
  py -3 -m venv .venv
)
if errorlevel 1 goto :venv_error

:check_python
if not exist ".venv\Scripts\python.exe" goto :venv_error
".venv\Scripts\python.exe" -c "import sys; sys.exit(sys.version_info < (3, 11))"
if errorlevel 1 goto :venv_error
goto :dependencies

:venv_error
(
  echo ПОМИЛКА: потрібен Python 3.11+ з python.org ^(галочка "Add to PATH" і "tcl/tk"^).
  pause
  exit /b 1
)

:dependencies
echo [1/3] Оновлюю pip...
call ".venv\Scripts\python.exe" -m pip install --upgrade pip
if errorlevel 1 (
  echo ПОМИЛКА: не вдалося оновити pip.
  pause
  exit /b 1
)

echo.
echo [2/3] Ставлю залежності MCP-сервера...
call ".venv\Scripts\python.exe" -m pip install -r requirements.txt
if errorlevel 1 (
  echo ПОМИЛКА: залежності не встановлено повністю.
  echo Перевір інтернет і повтори install.bat.
  pause
  exit /b 1
)

echo.
echo [3/3] Перевіряю IDE...
".venv\Scripts\python.exe" "%~dp0main.py" --selftest
if errorlevel 1 (
  echo ПОМИЛКА: самоперевірка IDE не пройдена.
  pause
  exit /b 1
)

echo.
echo ============================================
echo   ГОТОВО
echo ============================================
echo   IDE (з коду):      run_ide.bat
echo   IDE (.exe):        build_exe.bat  -^>  dist\BlackChpok\BlackChpok.exe
echo   Тести:             .venv\Scripts\python.exe -m unittest discover -s tests -v
echo.
pause
exit /b 0
