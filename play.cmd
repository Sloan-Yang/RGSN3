@echo off
setlocal
cd /d "%~dp0"
echo RGSN3 - Life preview. Close any running game window before rebuilding.
cargo run --locked --release --offline -- %*
if errorlevel 1 (
  echo Failed to build or start. Do not run a stale target\release\rgsn3.exe.
  pause
  exit /b 1
)
