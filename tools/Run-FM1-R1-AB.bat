@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R1-AB.ps1"
set "RC=%ERRORLEVEL%"
echo R1 A/B exit code: %RC%
pause
exit /b %RC%
