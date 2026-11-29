@echo off
setlocal
cd /d "%~dp0"
echo FM1 Studio Listening Mode: 1500 ms playback reserve.
echo Choose an FM-1 FWSC. Sound is delayed; use normal fm1-live.exe for playing live.
if not exist "%~dp0fm1-live.exe" (
  echo Missing fm1-live.exe. Extract the entire ZIP into one folder.
  pause
  exit /b 1
)
if "%~1"=="" (
  "%~dp0fm1-live.exe" --listen
) else (
  "%~dp0fm1-live.exe" --listen --fwsc "%~1" --mhz 240
)
set "RC=%ERRORLEVEL%"
if not "%RC%"=="0" pause
exit /b %RC%
