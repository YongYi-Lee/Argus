@echo off
rem LoL stats viewer (Streamlit). Opens http://localhost:8502 in your browser. Close this window to stop.
rem Keep this file ASCII-only: cmd parses it as cp950 before chcp takes effect.
chcp 65001 >nul
cd /d "%~dp0"
set PYTHONIOENCODING=utf-8
if not exist ".env" copy ".env.example" ".env" >nul
"%USERPROFILE%\.local\bin\uv.exe" run lol-stats
