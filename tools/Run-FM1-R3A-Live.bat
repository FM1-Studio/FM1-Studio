@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R3A-Live.ps1"
set "RC=%ERRORLEVEL%"
echo R3A live exit code: %RC%
pause
exit /b %RC%
