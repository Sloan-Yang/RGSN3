@echo off
setlocal
cd /d "%~dp0"
set "CARGO_TARGET_DIR=%CD%\target"
set "OUT=%CD%\target\portable-%RANDOM%-%RANDOM%"
if exist "%OUT%" exit /b 1
cargo build --locked --release --offline --bin rgsn3 || exit /b 1
mkdir "%OUT%" || exit /b 1
copy /y "target\release\rgsn3.exe" "%OUT%\rgsn3.exe" >nul || exit /b 1
copy /y "rules.json" "%OUT%\rules.json" >nul || exit /b 1
copy /y "PLAY.md" "%OUT%\PLAY.md" >nul || exit /b 1
copy /y "start-portable.cmd" "%OUT%\start-portable.cmd" >nul || exit /b 1
echo Portable local build: %OUT%
echo No game data, character cards or saves copied. Use start-portable.cmd.
