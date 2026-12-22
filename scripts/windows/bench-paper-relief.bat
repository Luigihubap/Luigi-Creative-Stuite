@echo off
rem Double-click or run from a terminal. Add -Quick for a one-minute run:  bench-paper-relief.bat -Quick
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0bench-paper-relief.ps1" %*
pause
