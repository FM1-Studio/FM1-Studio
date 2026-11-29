@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R4C-Soak.ps1"
set "RC=%ERRORLEVEL%"
echo R4C listening soak exit code: %RC%
pause
exit /b %RC%
