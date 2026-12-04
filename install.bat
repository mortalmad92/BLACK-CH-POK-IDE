@echo off
setlocal enableextensions
chcp 65001 >nul
cd /d "%~dp0"

echo ============================================
echo   BlackChpok AI - встановлення
echo ============================================
echo.

where py >nul 2>nul
if %errorlevel%==0 (
  py -m venv .venv
) else (
  python -m venv .venv
)
if not exist ".venv\Scripts\python.exe" (
  echo ПОМИЛКА: потрібен Python 3.11+ з python.org ^(галочка "Add to PATH" і "tcl/tk"^).
  pause
  exit /b 1
)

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
echo   IDE (.exe):        build_exe.bat  ->  dist\BlackChpok.exe
echo   Тести:             .venv\Scripts\python.exe -m unittest discover -s tests -v
echo.
pause
