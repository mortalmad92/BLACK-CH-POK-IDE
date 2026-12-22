@echo off
rem CHPOK-STABLE-REVIEW: 2026-12-13 | static-reviewed; runtime-tests=pending
rem Scope: correct nested errorlevel handling, interpreter validation and scoped build cleanup.
setlocal enableextensions
chcp 65001 >nul
cd /d "%~dp0..\" || exit /b 1

echo ============================================
echo   BlackChpok IDE - збірка .exe
echo ============================================
echo.

set "PY=%~dp0..\.venv\Scripts\python.exe"
if not exist "%PY%" (
  echo [1/4] .venv не знайдено - створюю...
  where py >nul 2>nul
  if errorlevel 1 (
    python -m venv .venv
  ) else (
    py -3 -m venv .venv
  )
  if errorlevel 1 goto :venv_error
)
if not exist "%PY%" goto :venv_error
"%PY%" -c "import sys; sys.exit(sys.version_info < (3, 11))"
if errorlevel 1 goto :venv_error
goto :pyinstaller

:venv_error
echo ПОМИЛКА: потрібен робочий Python 3.11+ ^(python.org^).
pause
exit /b 1

:pyinstaller
echo [1/4] Перевіряю PyInstaller...
"%PY%" -m PyInstaller --version >nul 2>nul
if errorlevel 1 (
  echo       встановлюю pyinstaller...
  "%PY%" -m pip install --upgrade pip
  "%PY%" -m pip install pyinstaller
  if errorlevel 1 (
    echo       pip не зміг - пробую вбудований завантажувач wheel
    "%PY%" "%~dp0..\tools\fetch_wheels.py" pyinstaller altgraph pefile pywin32-ctypes setuptools
  )
)
"%PY%" -m PyInstaller --version >nul 2>nul
if errorlevel 1 (
  echo ПОМИЛКА: PyInstaller недоступний. Див. BUILD_UK.md, розділ "Якщо немає мережі".
  pause
  exit /b 1
)

echo [2/4] Самоперевірка коду...
"%PY%" "%~dp0..\main.py" --selftest
if errorlevel 1 (
  echo ПОМИЛКА: самоперевірка не пройдена.
  pause
  exit /b 1
)

echo.
echo [3/4] Підготовка збірки...
rem PyInstaller --clean handles its own build data. Do not erase entire dist/build trees.

echo.
echo [4/4] Збираю BlackChpok.exe (це може зайняти 1-3 хвилини)...
"%PY%" -m PyInstaller --noconfirm --clean "%~dp0..\BlackChpokIDE.spec"
if errorlevel 1 (
  echo.
  echo ПОМИЛКА збірки. Повний лог - вище.
  pause
  exit /b 1
)

if not exist "%~dp0..\dist\BlackChpok\BlackChpok.exe" (
  echo ПОМИЛКА: dist\BlackChpok\BlackChpok.exe не створено.
  pause
  exit /b 1
)

echo.
echo ============================================
echo   ГОТОВО: dist\BlackChpok\BlackChpok.exe
echo ============================================
for %%F in ("%~dp0..\dist\BlackChpok\BlackChpok.exe") do echo   Розмір: %%~zF байт
echo.
echo   Запуск: dist\BlackChpok\BlackChpok.exe "C:\шлях\до\проєкту"
echo   Перевірка без вікна: dist\BlackChpok\BlackChpok.exe --selftest
echo.
pause
exit /b 0
