@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R5C-Burst.ps1"
set "RC=%ERRORLEVEL%"
echo R5C burst diagnostic exit code: %RC%
pause
exit /b %RC%
