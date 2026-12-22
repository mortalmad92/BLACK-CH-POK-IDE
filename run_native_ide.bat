@echo off
setlocal DisableDelayedExpansion
set "local_migration="
if /i "%~1"=="--migration-local" set "local_migration=-LocalOnly"
if defined local_migration goto prepare_migration
if /i "%~1"=="--migration" (
    call :prepare_migration
    if errorlevel 1 goto failed
    exit /b 0
)
powershell.exe -NoLogo -NoProfile -File "%~dp0tools\blackchpok_install_windows_ide.ps1"
if errorlevel 1 goto failed
set "app=%~dp0rust\native_menu\target\release\blackchpok.exe"
set "workspace=%~dp0."
if not "%~1"=="" set "workspace=%~f1"
if not exist "%app%" (
    echo Native IDE missing. Build it with: 1>&2
    echo cargo build --release --locked --manifest-path "%~dp0rust\native_menu\Cargo.toml" 1>&2
    goto failed
)
if not exist "%workspace%\." (
    echo Workspace folder not found: "%workspace%" 1>&2
    goto failed
)
"%app%" --native-workspace "%workspace%"
if errorlevel 1 goto failed
exit /b 0
:failed
if not defined CI pause
exit /b 1

:prepare_migration
set "shell=%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe"
if exist "%USERPROFILE%\.cache\codex-runtimes\codex-primary-runtime\dependencies\native\powershell\pwsh.exe" set "shell=%USERPROFILE%\.cache\codex-runtimes\codex-primary-runtime\dependencies\native\powershell\pwsh.exe"
if exist "%ProgramFiles%\PowerShell\7\pwsh.exe" set "shell=%ProgramFiles%\PowerShell\7\pwsh.exe"
if exist "%LOCALAPPDATA%\Microsoft\PowerShell\7\pwsh.exe" set "shell=%LOCALAPPDATA%\Microsoft\PowerShell\7\pwsh.exe"
"%shell%" -NoLogo -NoProfile -File "%~dp0tools\start_native_migration.ps1" -OpenIde %local_migration%
exit /b %errorlevel%
