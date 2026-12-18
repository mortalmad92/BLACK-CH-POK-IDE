@echo off
call "%~dp0start_light_node.bat" --headless
exit /b %ERRORLEVEL%
