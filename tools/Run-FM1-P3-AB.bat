@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-P3-AB.ps1"
set "RC=%ERRORLEVEL%"
echo P3 A/B exit code: %RC%
pause
exit /b %RC%
