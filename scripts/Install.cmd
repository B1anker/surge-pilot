@echo off
setlocal
title Surge Pilot Setup (Install to This PC)

set "SRC=%~dp0surge-pilot.exe"
if not exist "%SRC%" (
  echo [ERROR] surge-pilot.exe was not found in this folder.
  echo Please extract ALL files from the zip first, then double-click Install.cmd.
  pause
  exit /b 1
)

echo Surge Pilot installs per user -- no admin rights and no terminal needed.
echo Target: %LOCALAPPDATA%\Programs\Surge Pilot\surge-pilot.exe
echo.

set "DST_DIR=%LOCALAPPDATA%\Programs\Surge Pilot"
set "DST_EXE=%DST_DIR%\surge-pilot.exe"
if not exist "%DST_DIR%" mkdir "%DST_DIR%"

copy /y "%SRC%" "%DST_EXE%" >nul
if errorlevel 1 (
  echo [ERROR] Could not write %DST_EXE%.
  echo A Surge Pilot window may be open from that folder. Close it and run Install.cmd again.
  pause
  exit /b 1
)

if exist "%~dp0README-Windows.md" copy /y "%~dp0README-Windows.md" "%DST_DIR%\README-Windows.md" >nul
if exist "%~dp0AppIcon.ico" copy /y "%~dp0AppIcon.ico" "%DST_DIR%\AppIcon.ico" >nul

powershell -NoProfile -NonInteractive -Command "$ws = New-Object -ComObject WScript.Shell; $exe = '%DST_EXE%'; $d = '%DST_DIR%'; foreach ($p in @(([Environment]::GetFolderPath('Desktop') + '\Surge Pilot.lnk'), ([Environment]::GetFolderPath('Programs') + '\Surge Pilot.lnk'))) { $s = $ws.CreateShortcut($p); $s.TargetPath = $exe; $s.WorkingDirectory = $d; $s.IconLocation = ($exe + ',0'); $s.Description = 'Surge Pilot'; $s.Save() }"
if errorlevel 1 (
  echo [WARN] Shortcuts could not be created, but the app was installed to %DST_DIR%.
) else (
  echo Desktop and Start Menu shortcuts created: Surge Pilot
)

echo.
echo Done! Launching Surge Pilot from the installed location...
start "" "%DST_EXE%" <nul >nul 2>&1

echo Note: updates from GitHub Releases can also be installed inside the app.
timeout /t 6 /nobreak >nul
exit /b 0
