@echo off
rem Double-click to build and open the NarratorForge desktop app.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\start_desktop.ps1"
if errorlevel 1 pause
