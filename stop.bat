@echo off
rem Stop the LoL stats viewer (whatever is listening on port 8502).
rem Keep this file ASCII-only: cmd parses it as cp950 before chcp takes effect.
powershell -NoProfile -Command "$c = Get-NetTCPConnection -LocalPort 8502 -State Listen -ErrorAction SilentlyContinue; if ($c) { $c | ForEach-Object { taskkill /PID $_.OwningProcess /T /F } } else { 'viewer is not running' }"
