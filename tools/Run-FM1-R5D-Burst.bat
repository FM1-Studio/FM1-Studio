@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R5D-Burst.ps1"
set "RC=%ERRORLEVEL%"
echo R5D burst diagnostic exit code: %RC%
pause
exit /b %RC%
