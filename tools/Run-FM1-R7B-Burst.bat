@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R7B-Burst.ps1"
set "RC=%ERRORLEVEL%"
echo R7B burst diagnostic exit code: %RC%
pause
exit /b %RC%
