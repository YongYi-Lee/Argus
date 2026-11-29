# 發新版：build、簽名、產生 latest.json、建 GitHub Release。
# 用法：先把 app\src-tauri\tauri.conf.json、app\src-tauri\Cargo.toml、app\package.json 的版本號改好、commit、push，再執行
#   .\scripts\release.ps1                 # release notes 用 GitHub 自動產生
#   .\scripts\release.ps1 -Notes notes.md # 自己寫的 release notes
# 需要：gh 已登入、updater 私鑰在 %USERPROFILE%\.tauri\argus.key（或用 $env:ARGUS_KEY 指定）
param([string]$Notes)
$ErrorActionPreference = "Stop"
$repo = "YongYi-Lee/Argus"
$root = Split-Path $PSScriptRoot
$app = Join-Path $root "app"

$version = (Get-Content (Join-Path $app "src-tauri\tauri.conf.json") -Raw | ConvertFrom-Json).version
$tag = "v$version"
$key = if ($env:ARGUS_KEY) { $env:ARGUS_KEY } else { Join-Path $HOME ".tauri\argus.key" }
if (-not (Test-Path $key)) { throw "找不到 updater 私鑰：$key" }

# 發版前檢查：工作目錄乾淨、已推上去、tag 還沒用過
if (git -C $root status --porcelain) { throw "還有沒 commit 的變更" }
git -C $root fetch -q origin main
if ((git -C $root rev-parse HEAD) -ne (git -C $root rev-parse origin/main)) { throw "本機 main 和 origin/main 不同步，先 push" }
if ((gh release list -R $repo --json tagName -q ".[].tagName") -contains $tag) { throw "$tag 已經發過了，先改版本號" }

Write-Host "打包 $tag…"
$env:TAURI_SIGNING_PRIVATE_KEY = $key
Push-Location $app
try {
  npm run tauri build
  if ($LASTEXITCODE -ne 0) { throw "build 失敗" }
} finally { Pop-Location }

$bundle = Join-Path $app "src-tauri\target\release\bundle"
$setup = Join-Path $bundle "nsis\Argus_${version}_x64-setup.exe"
$msi = Join-Path $bundle "msi\Argus_${version}_x64_en-US.msi"
$sig = Get-Content "$setup.sig" -Raw

$latest = [ordered]@{
  version   = $version
  notes     = "Argus $tag"
  pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
  platforms = @{
    "windows-x86_64" = @{
      signature = $sig.Trim()
      url       = "https://github.com/$repo/releases/download/$tag/Argus_${version}_x64-setup.exe"
    }
  }
}
$latestPath = Join-Path $bundle "latest.json"
[IO.File]::WriteAllText($latestPath, ($latest | ConvertTo-Json -Depth 5))

# 外面要包 @()：if 只回一個元素時 PowerShell 會拆成字串，splat 就壞掉
$notesArgs = @(if ($Notes) { "--notes-file", $Notes } else { "--generate-notes" })
gh release create $tag -R $repo --target main --title "Argus $tag" @notesArgs $setup $msi $latestPath
if ($LASTEXITCODE -ne 0) { throw "建立 release 失敗" }
