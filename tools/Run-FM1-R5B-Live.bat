@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R5B-Live.ps1"
set "RC=%ERRORLEVEL%"
echo R5B Live A/B exit code: %RC%
pause
exit /b %RC%
