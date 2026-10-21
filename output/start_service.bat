@echo off
setlocal
cd /d "%~dp0" || exit /b 2
if not exist "%~dp0WeaselLabServer.exe" exit /b 2
start "" "%~dp0WeaselLabServer.exe"
