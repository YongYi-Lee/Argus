# Argus — LoL 台服戰績工具

Windows 桌面程式。開著 LoL 客戶端就能用，**不需要 Riot API 金鑰**，自動用你目前登入的帳號。

名字取自希臘神話裡長著一百隻眼睛、永遠有眼睛醒著的巨人：選角就看穿對面誰雙排、誰上一把遇過。

| 功能 | 說明 |
|---|---|
| 戰績 | 匯入最近 1000 場（所有模式，含大亂鬥、競技場），打完一場自動更新；本機會一直累積 |
| 單場分析 | 雙方數據、標籤、戰犯分析、經濟差曲線、出裝順序、龍塔事件 |
| 英雄統計 | 各英雄勝率與表現 |
| 自動接受 | 排到對戰自動按接受；關掉視窗會縮到系統匣，照樣運作 |
| 這場對局 | 選角和遊戲中標出雙方的雙排到五排，以及「最近遇過」的人（上一把、今天） |
| 雙排／最近遇過 | 常一起打的隊友、遇過的人和對他們的勝率 |
| 查玩家 | 用「名字#標籤」查別人的戰績 |
| 大混亂出裝 | 大亂鬥大混亂的英雄評級、推薦出裝（含勝率）、技能加點、強化符文排名，資料來自 OP.GG，每天自動更新 |

## 安裝

1. 到 [Releases](../../releases) 下載最新版的 `Argus_x.y.z_x64-setup.exe`，執行安裝。
2. Windows 可能跳出「Windows 已保護您的電腦」：這是因為程式沒有付費簽章。按「其他資訊」→「仍要執行」。
3. 先開 LoL 客戶端並登入，再開 Argus，按「從 SGP 更新」匯入戰績。

資料存在 `%APPDATA%\io.github.argus\`，只在你自己的電腦上。

## 限制

- 目前只支援台服。
- 所有功能都要開著客戶端；只看已匯入的戰績可以不開。
- 戰績透過客戶端的非官方介面（SGP）讀取，Riot 改版可能失效。程式不改遊戲檔案、不注入程式。

## 開發

需要 Node.js 和 Rust。

```powershell
cd app
npm install
npm run tauri dev     # 開發模式
npm run tauri build   # 打包安裝檔，輸出在 app\src-tauri\target\release\bundle\
```

測試：`npx vitest run`（前端）、`cargo test`（在 `app\src-tauri`）。

### 發新版

App 內建自動更新（讀 Release 裡的 `latest.json`），安裝檔要用 updater 私鑰簽名。私鑰在 `%USERPROFILE%\.tauri\argus.key`，**不在 repo 裡，弄丟了已安裝的人就收不到更新**，務必備份。

1. 把 `app\src-tauri\tauri.conf.json`、`app\src-tauri\Cargo.toml`、`app\package.json` 的版本號改成新版，commit、push。
2. 執行 `.\scripts\release.ps1`（可加 `-Notes notes.md` 指定 release notes），會 build、簽名、產生 `latest.json` 並建 GitHub Release。

## 授權與聲明

標籤規則、隊伍統計移植自 [LeagueAkari](https://github.com/Hanxven/LeagueAkari)（MIT License），授權全文見 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

Argus isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties. Riot Games, and all associated properties are trademarks or registered trademarks of Riot Games, Inc.
