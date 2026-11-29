@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R7A-Burst.ps1"
set "RC=%ERRORLEVEL%"
echo R7A burst diagnostic exit code: %RC%
pause
exit /b %RC%
