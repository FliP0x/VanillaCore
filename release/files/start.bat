@echo off
rem Starts the server on this computer. The world is kept in the folder "world"; type stop to save and quit.
cd /d "%~dp0"
title Voxspire server
rem Data of an older version of Minecraft is made again.
findstr /c:"Minecraft 26.4.1," data\ready.txt >nul 2>nul || powershell -NoProfile -ExecutionPolicy Bypass -File setup.ps1
findstr /c:"Minecraft 26.4.1," data\ready.txt >nul 2>nul || (
    pause
    exit /b 1
)
rem After a planned restart the server ends with the number 75 and is started again.
set VOXSPIRE_RESTARTS=1
rem The server opens its own window and then this one closes, unless it is started with -nogui.
set VOXSPIRE_WINDOW=%~f0
:again
"%~dp0voxspire.exe" --data data %*
if errorlevel 75 if not errorlevel 76 goto again
if errorlevel 76 if not errorlevel 77 exit /b 0
if not "%errorlevel%"=="0" (
    echo.
    echo The server stopped because of an error. The end of logs\latest.log says what happened.
)
pause
