@echo off
rem Brings back an earlier state of the world. Stop the server first. The world of today is kept under another name.
cd /d "%~dp0"
title Voxspire: restore a backup
"%~dp0voxspire.exe" --data data --restore %*
pause
