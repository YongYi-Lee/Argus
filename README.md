# lol-stats — 個人用 LoL 戰績工具

本機 Streamlit 網頁（http://localhost:8502），資料來自 Riot 官方 API，台服 TW2。

| 頁面 | 功能 |
|---|---|
| 戰績查詢 | Riot ID 查牌位、最近對局（可篩大亂鬥 / 單雙排…） |
| 單場分析 | 雙方數據、傷害、經濟差曲線、個人經濟、出裝順序、龍 / 塔事件 |
| 即時對局 | 遊戲中（載入畫面後）查 10 人牌位、最近 10 場 |
| 我的英雄統計 | 對局同步到本機，算各英雄勝率、成裝勝率、符文頁、召喚師技能 |
| 客戶端符文 | 選角時讀你選的英雄，把你自己勝率最高的符文頁寫進客戶端 |

## 第一次使用

1. 到 https://developer.riotgames.com 用 Riot 帳號登入，複製 **Development API Key**（RGAPI-…）
2. 雙擊 `run.bat`，瀏覽器會打開
3. 左邊「設定」貼 key、填預設 Riot ID（例如 `名字#TW2`）→ 儲存

開發用 key **每 24 小時失效**，過期時頁面會提示，回去重新產生再貼一次。
想免每天換：在 developer portal 用 Register Product 申請 Personal API Key（自用、不需審核大流量）。

## 桌面 app

雙擊 `setup_desktop.bat` 一次（裝 pywebview、建立桌面與開始功能表的「LoL 戰績」捷徑）。
之後點捷徑就開獨立視窗，打叉即結束，不用 `run.bat` / `stop.bat`。啟動失敗會在視窗裡顯示 `data/desktop.log`。

## 額度

個人 / 開發 key：每秒 20 次、每 2 分鐘 100 次。程式內建限流，超過會自動等待。
對局抓過一次就存在 `data/lol.db`，之後不再耗額度。

## 檔案

- `.env`：API key 與設定（不要分享）
- `data/`：對局快取、Data Dragon 靜態資料
- `stop.bat`：關掉背景執行的網頁
- `setup_desktop.bat`、`tools/create_shortcut.ps1`、`assets/lolstats.ico`：桌面 app 捷徑；程式在 `src/lolstats/desktop.py`

Riot Games 法律聲明：lol-stats isn't endorsed by Riot Games and doesn't reflect the views or opinions of Riot Games or anyone officially involved in producing or managing Riot Games properties.
