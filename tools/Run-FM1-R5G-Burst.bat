@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R5G-Burst.ps1"
set "RC=%ERRORLEVEL%"
echo R5G burst diagnostic exit code: %RC%
pause
exit /b %RC%
