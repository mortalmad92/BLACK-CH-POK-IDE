@echo off
setlocal DisableDelayedExpansion
set "app=%~dp0rust\native_menu\target\release\blackchpok-menu.exe"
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
