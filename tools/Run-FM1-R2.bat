@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R2.ps1"
set "RC=%ERRORLEVEL%"
echo R2 exit code: %RC%
pause
exit /b %RC%
