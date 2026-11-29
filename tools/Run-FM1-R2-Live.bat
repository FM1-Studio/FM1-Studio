@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R2-Live.ps1"
set "RC=%ERRORLEVEL%"
echo Live diagnostics exit code: %RC%
pause
exit /b %RC%
