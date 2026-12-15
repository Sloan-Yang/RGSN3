@echo off
setlocal
set "PREV_CP="
for /f "tokens=2 delims=:" %%A in ('chcp') do set "PREV_CP=%%A"
chcp 65001 >nul
cd /d "%~dp0"
set "CARGO_TARGET_DIR=%CD%\target"
set "GAME=%CARGO_TARGET_DIR%\release\rgsn3.exe"
if not exist captures mkdir captures
if not exist logs mkdir logs
if exist logs\verify.log copy /y logs\verify.log logs\verify-previous.log >nul
if not defined RGSN3_ROOT if exist resources.txt set /p RGSN3_ROOT=<resources.txt
if not defined RGSN3_ROOT if exist data\js3_00_00_00.pp set "RGSN3_ROOT=%CD%\data"
> logs\verify.log echo RGSN3 local checks %date% %time% %PROCESSOR_ARCHITECTURE%
call :step "Build release (this may take a few minutes)"
cargo build --locked --release --offline --bin rgsn3 >> logs\verify.log 2>&1 || goto failed
call :step "Compile and run unit tests (first build can take a few minutes)"
cargo test --locked --release --offline >> logs\verify.log 2>&1 || goto failed
call :step "Check local game resources and integration tests"
cargo test --locked --release --offline --lib -- --ignored >> logs\verify.log 2>&1 || goto failed
cargo test --locked --release --offline --bin rgsn3 -- --ignored >> logs\verify.log 2>&1 || goto failed
call :step "Resource audit"
"%GAME%" --audit >> logs\verify.log 2>&1 || goto failed
call :step "Inventory and sample local action banks"
"%GAME%" --motions >> logs\verify.log 2>&1 || goto failed
call :step "F7 pose and GPU sweep"
"%GAME%" --deck-check >> logs\verify.log 2>&1 || goto failed
call :step "Model and audio check"
"%GAME%" --check >> logs\verify.log 2>&1 || goto failed
call :step "Window, input and screenshots"
"%GAME%" --smoke >> logs\verify.log 2>&1 || goto failed
call :step "In-world input, posture changes and return to standing"
"%GAME%" --smoke-postures >> logs\verify.log 2>&1 || goto failed
call :step "Garment removal, ground pickup and wardrobe restore"
"%GAME%" --smoke-clothing >> logs\verify.log 2>&1 || goto failed
call :step "F7 direct interaction, pointer control, bedside sleep and return"
"%GAME%" --smoke-controls >> logs\verify.log 2>&1 || goto failed
call :step "Manual paired routes, tempo, response, sound and exits"
"%GAME%" --smoke-links >> logs\verify.log 2>&1 || goto failed
call :step "Interaction paths and paired resource timings"
"%GAME%" --triggers >> logs\verify.log 2>&1 || goto failed
call :step "Paired animation timing and contact"
"%GAME%" --pairs >> logs\verify.log 2>&1 || goto failed
call :step "Daylight GPU tour"
"%GAME%" --tour >> logs\verify.log 2>&1 || goto failed
call :step "Night GPU tour"
"%GAME%" --tour-night >> logs\verify.log 2>&1 || goto failed
call :step "Render character and wardrobe test sheets"
"%GAME%" --compat >> logs\verify.log 2>&1 || goto failed
echo COMPLETED %date% %time% >> logs\verify.log
echo Checks complete. Review logs\verify.log, resources.json, triggers.json, pairs.json, motions.json, deck.json, compat.json and captures.
if defined PREV_CP chcp %PREV_CP% >nul
exit /b 0
:step
set "STEP=%~1"
echo [%time%] %~1
echo [%time%] %~1 >> logs\verify.log
exit /b 0
:failed
type logs\verify.log
echo FAILED: "%STEP%" >> logs\verify.log
echo FAILED: "%STEP%". No fallback to an old executable.
pause
if defined PREV_CP chcp %PREV_CP% >nul
exit /b 1
