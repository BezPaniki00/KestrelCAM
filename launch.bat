@echo off
setlocal
cd /d "%~dp0"
if exist ".local\cargo\bin\cargo.exe" (
    set "CARGO_HOME=%~dp0.local\cargo"
    set "RUSTUP_HOME=%~dp0.local\rustup"
    set "PATH=%~dp0.local\cargo\bin;%PATH%"
)
echo ========================================================
echo                  Starting OpenMill...
echo ========================================================
echo.
if /I "%~1"=="--debug" (
    shift
    echo Building and running OpenMill in Debug mode...
    echo Capturing the console output to openmill.log so any GPU /
    echo shader error survives an unexpected exit.
    echo.
    cargo run --locked -p openmill-ui %1 %2 %3 %4 %5 %6 %7 %8 %9 >openmill.log 2>&1
) else (
    echo Building and running OpenMill in Release mode...
    echo ^(Pass --debug or run scripts\run.ps1 for debug mode.^)
    echo Capturing the console output to openmill.log so any GPU /
    echo shader error survives an unexpected exit.
    echo.
    cargo run --release --locked -p openmill-ui %* >openmill.log 2>&1
)
set "OPENMILL_EXIT=%ERRORLEVEL%"

echo.
echo ========================================================
echo OpenMill exited with code %OPENMILL_EXIT%.
echo Full output is in openmill.log next to this script.
echo ========================================================
if not "%OPENMILL_EXIT%"=="0" (
    type openmill.log
    pause
)
exit /b %OPENMILL_EXIT%
