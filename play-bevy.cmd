@echo off
setlocal
cd /d "%~dp0"
if not exist "target\release\rgsn3_bevy.exe" (
    call bevy_preview\build.cmd --game || exit /b 1
    cd /d "%~dp0"
)
"%~dp0target\release\rgsn3_bevy.exe" %*
exit /b %errorlevel%
