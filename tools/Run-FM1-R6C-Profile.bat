@echo off
setlocal
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0Run-FM1-R6C-Profile.ps1"
set "RC=%ERRORLEVEL%"
echo R6C PGO profiling diagnostic exit code: %RC%
pause
exit /b %RC%
