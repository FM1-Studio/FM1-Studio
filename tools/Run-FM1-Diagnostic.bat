@echo off
setlocal
set "EXE=%~dp0fm1-live.exe"
if not exist "%EXE%" (
  echo Put this BAT and fm1-studio-diagnostic.ps1 beside fm1-live.exe.
  pause
  exit /b 1
)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0fm1-studio-diagnostic.ps1" -Emulator "%EXE%"
set "RC=%ERRORLEVEL%"
echo Diagnostic exit code: %RC%
pause
exit /b %RC%
