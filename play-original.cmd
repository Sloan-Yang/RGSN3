@echo off
setlocal
set "RGSN3_ORIGINAL=1"
call "%~dp0play.cmd" %*
exit /b %errorlevel%
