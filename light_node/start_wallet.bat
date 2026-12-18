@echo off
call "%~dp0start_light_node.bat" --wallet
if errorlevel 1 pause
