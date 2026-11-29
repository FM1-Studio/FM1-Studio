@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R6B-Burst.ps1"
set "RC=%ERRORLEVEL%"
echo R6B burst diagnostic exit code: %RC%
pause
exit /b %RC%
