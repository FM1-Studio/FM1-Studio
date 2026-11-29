@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R4B.ps1"
set "RC=%ERRORLEVEL%"
echo R4B playback reserve exit code: %RC%
pause
exit /b %RC%
