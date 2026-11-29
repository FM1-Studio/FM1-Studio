@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-Performance.ps1"
set "RC=%ERRORLEVEL%"
echo Performance diagnostic exit code: %RC%
pause
exit /b %RC%
