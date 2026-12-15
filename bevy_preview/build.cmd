@echo off
setlocal
cd /d "%~dp0"
if not defined BLENDER set "BLENDER=D:\Software\blender-5.2.5-windows-x64\blender-5.2.5-windows-x64\blender.exe"
set "CARGO_TARGET_DIR=%CD%\target"
set "OUT=%CD%\..\target\release"
if /i "%~1"=="--game" goto build
set "REBUILD=0"
if /i "%~1"=="--rebuild-art" set "REBUILD=1"
if not exist assets\room.glb set "REBUILD=1"
if not exist assets\room-diffuse.rgba16f set "REBUILD=1"
if not exist assets\room-specular.rgba16f set "REBUILD=1"
if %REBUILD%==1 (
    call :blender room || exit /b 1
    call :blender bounce || exit /b 1
)
if /i "%~1"=="--rebuild-art" goto street
if exist assets\avenue.glb goto resident
:street
wsl.exe --exec sh -c "PATH=$HOME/miniconda3/bin:$PATH exec python3 art/avenue_paint.py" || exit /b 1
call :blender avenue || exit /b 1
:resident
if /i "%~1"=="--rebuild-art" goto actor
if exist assets\sample_004.glb goto build
:actor
call :blender resident || exit /b 1
:build
cargo build --locked --release -j 10 || exit /b 1
if not exist "%OUT%" mkdir "%OUT%" || exit /b 1
if /i "%~1"=="--game" goto install
if not exist "%OUT%\rgsn3_bevy_assets" mkdir "%OUT%\rgsn3_bevy_assets" || exit /b 1
for %%F in (room.glb avenue.glb sample_004.glb room-specular.rgba16f room-diffuse.rgba16f) do copy /Y "assets\%%F" "%OUT%\rgsn3_bevy_assets\%%F" >nul || exit /b 1
:install
copy /Y "%CARGO_TARGET_DIR%\release\rgsn3_bevy.exe" "%OUT%\rgsn3_bevy.exe" || exit /b 1
exit /b 0
:blender
"%BLENDER%" -b --factory-startup -t 6 --python-exit-code 1 -P "art\%1.py"
exit /b %errorlevel%
