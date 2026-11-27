# 建立桌面與開始功能表捷徑：雙擊 → 開 LoL 戰績視窗（不跳黑窗），打叉就結束。
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
$pythonw = Join-Path $root '.venv\Scripts\pythonw.exe'
if (-not (Test-Path $pythonw)) { throw "找不到 $pythonw，請先跑 uv sync" }
$icon = Join-Path $root 'assets\lolstats.ico'
$ws = New-Object -ComObject WScript.Shell
$targets = @(
    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'LoL 戰績.lnk'),
    (Join-Path ([Environment]::GetFolderPath('Programs')) 'LoL 戰績.lnk')
)
foreach ($lnk in $targets) {
    $s = $ws.CreateShortcut($lnk)
    $s.TargetPath = $pythonw
    $s.Arguments = '-m lolstats.desktop'
    $s.WorkingDirectory = $root
    $s.IconLocation = "$icon,0"
    $s.Description = 'LoL 戰績'
    $s.Save()
    Write-Host "已建立：$lnk"
}
