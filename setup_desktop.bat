@echo off
rem One-time setup for the desktop app: installs pywebview, then creates Desktop + Start Menu shortcuts.
rem Run again any time to rebuild the shortcuts. Keep this file ASCII-only (cmd parses it as cp950).
chcp 65001 >nul
cd /d "%~dp0"
if not exist ".env" copy ".env.example" ".env" >nul
"%USERPROFILE%\.local\bin\uv.exe" sync || goto :fail
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0tools\create_shortcut.ps1" || goto :fail
echo.
echo Done. Double-click the shortcut on your Desktop to open the app.
pause
exit /b 0
:fail
echo.
echo Setup failed. See the messages above.
pause
exit /b 1
