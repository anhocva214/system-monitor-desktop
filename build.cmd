@echo off
rem Build System Monitor cho Windows: bam dup file nay la xong.
rem   build.cmd       -> file .exe + 2 bo cai (setup .exe va .msi)
rem   build.cmd exe   -> chi file .exe, nhanh hon, khong tao bo cai
rem Chu khong dau de cmd hien dung tren moi may.
setlocal EnableExtensions
title Build System Monitor
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
set "BUNDLE=1"
if /i "%~1"=="exe" set "BUNDLE=0"
set "OUT=%~dp0src-tauri\target\release"

echo.
echo === 1/4 Kiem tra cong cu ===
where node >nul 2>nul
if errorlevel 1 goto :no_node
where cargo >nul 2>nul
if errorlevel 1 goto :no_rust
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
set "VCPATH="
if exist "%VSWHERE%" for /f "usebackq delims=" %%i in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VCPATH=%%i"
if not defined VCPATH goto :no_msvc
for /f "delims=" %%v in ('node --version') do echo   Node.js   %%v
for /f "delims=" %%v in ('cargo --version') do echo   %%v
echo   C++ build tools: %VCPATH%

echo.
echo === 2/4 Tat app neu dang chay ===
tasklist /fi "imagename eq system-monitor.exe" 2>nul | find /i "system-monitor.exe" >nul
if errorlevel 1 goto :not_running
echo   App System Monitor dang chay - phai tat thi moi ghi de duoc file .exe.
choice /c YN /m "  Tat app de build"
if errorlevel 2 goto :fail
taskkill /im system-monitor.exe /f >nul 2>nul
timeout /t 2 /nobreak >nul
:not_running
echo   OK

echo.
echo === 3/4 Thu vien JavaScript ===
if exist "node_modules\" goto :deps_ok
echo   Chua co node_modules - dang cai theo package-lock.json...
call npm ci
if errorlevel 1 goto :fail
:deps_ok
echo   OK

echo.
echo === 4/4 Build - lan dau mat vai phut ===
if "%BUNDLE%"=="1" (
  call npm run tauri build
) else (
  call npm run tauri build -- --no-bundle
)
if errorlevel 1 goto :fail

echo.
echo === BUILD XONG ===
echo   App chay truc tiep: "%OUT%\system-monitor.exe"
if not "%BUNDLE%"=="1" goto :done
for %%f in ("%OUT%\bundle\nsis\*.exe") do echo   Bo cai setup:       "%%~ff"
for %%f in ("%OUT%\bundle\msi\*.msi") do echo   Bo cai MSI:         "%%~ff"
start "" explorer "%OUT%\bundle"
:done
echo.
pause
exit /b 0

:no_node
echo   [LOI] Chua co Node.js. Cai ban LTS tai https://nodejs.org
echo         hoac chay: winget install OpenJS.NodeJS.LTS
goto :fail
:no_rust
echo   [LOI] Chua co Rust. Cai tai https://rustup.rs
echo         hoac chay: winget install Rustlang.Rustup
goto :fail
:no_msvc
echo   [LOI] Chua co Visual Studio Build Tools - phan C++ "Desktop development with C++".
echo         Tai tai https://visualstudio.microsoft.com/visual-cpp-build-tools/
goto :fail

:fail
echo.
echo === BUILD THAT BAI - xem thong bao loi o tren ===
pause
exit /b 1
