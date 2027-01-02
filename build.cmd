@echo off
setlocal
if not defined CARGO_HOME if exist "%USERPROFILE%\.cargo" set "CARGO_HOME=%USERPROFILE%\.cargo"
if defined CARGO_HOME if exist "%CARGO_HOME%\bin" set "PATH=%CARGO_HOME%\bin;%PATH%"
cargo %*
exit /b %ERRORLEVEL%