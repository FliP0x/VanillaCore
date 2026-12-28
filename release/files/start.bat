@echo off
rem Starts the server on this computer. The world is kept in the folder "world"; type stop to save and quit.
cd /d "%~dp0"
title Voxspire server
if not exist data\ready.txt powershell -NoProfile -ExecutionPolicy Bypass -File setup.ps1
if not exist data\ready.txt (
    pause
    exit /b 1
)
rem After a planned restart the server ends with the number 75 and is started again.
set VOXSPIRE_RESTARTS=1
:again
"%~dp0voxspire.exe" --data data %*
if errorlevel 75 if not errorlevel 76 goto again
if not "%errorlevel%"=="0" (
    echo.
    echo The server stopped because of an error. The end of logs\latest.log says what happened.
)
pause
