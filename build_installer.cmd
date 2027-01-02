@echo off
setlocal
cd /d "%~dp0"

call "%~dp0build.cmd" build --offline --release -p mossc-ui -p mossc-cli -p mossc-installer
if errorlevel 1 exit /b 1

pwsh -NoProfile -File "%~dp0scripts\pack_prefix_plugin.ps1"
if errorlevel 1 exit /b 1

pwsh -NoProfile -File "%~dp0scripts\pack_installer.ps1"
if errorlevel 1 exit /b 1

exit /b 0