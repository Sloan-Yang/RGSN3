@echo off
setlocal
set "RGSN3_ORIGINAL="
set "RGSN3_PREVIEW_CHARACTER=%~dp0mio-preview\sample_004.pp"
call "%~dp0play.cmd" %*
exit /b %errorlevel%
