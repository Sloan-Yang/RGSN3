@echo off
setlocal DisableDelayedExpansion
cd /d "%~dp0"
if defined RGSN3_ROOT goto launch
if exist resources.txt set /p RGSN3_ROOT=<resources.txt
if defined RGSN3_ROOT goto launch
if exist data\js3_00_00_00.pp goto launch
set /p "RGSN3_ROOT=Path to your local game folder or its data directory: "
if not defined RGSN3_ROOT exit /b 1
:launch
rgsn3.exe %*
if errorlevel 1 (
  echo Check RGSN3_ROOT or the path in resources.txt. Use an unquoted directory path.
  pause
  exit /b 1
)
