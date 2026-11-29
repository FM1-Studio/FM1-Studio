@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R3B-AB.ps1"
set "RC=%ERRORLEVEL%"
echo R3B A/B exit code: %RC%
pause
exit /b %RC%
