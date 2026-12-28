@echo off
rem Starts the server so that others can join. Every player needs an invite; README.txt tells how.
call "%~dp0start.bat" --listen 0.0.0.0:25565 --accounts true %*
