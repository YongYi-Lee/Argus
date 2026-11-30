# 驗證：省流量、海克斯辨識修正（2026-11-30 改，還沒 commit、還沒發版）

給下一個 session：照這份帶使用者測一輪，測完把結果填在最下面「結果」，有問題就修。
背景說明見 `docs/機制說明.md`。

## 這次改了什麼

| # | 改動 | 檔案 |
|---|---|---|
| 1 | 下載開壓縮（reqwest 加 `gzip`、`brotli`）。OP.GG 一隻英雄 3 頁 2.24 MB → 0.22 MB，全部約 390 MB → 38 MB；SGP 戰績也會壓 | `Cargo.toml` |
| 2 | 選角、載入、遊戲中（`ChampSelect`/`GameStart`/`InProgress`/`Reconnect`）不在背景重抓 OP.GG；抓到一半進選角就停，perf.log 記 `opgg_refresh` 帶 `paused: true` | `opgg.rs`、`lib.rs` |
| 3 | OCR 截圖範圍從高 30–50%、寬 8–92% 縮到高 37–44%、寬 15–85%（卡名實測在 40.1%，中心 x 21–79%；商店裝備名在 30%、說明文字 46–49% 都排除） | `ocr.rs` 的 `AREA` |
| 4 | 升到選卡等級時截 5 秒（復活後在泉水升級，選卡畫面會馬上出來，以前要等下次死掉才截） | `ocr.rs` 的 `Scan::update` |
| 5 | 固定讀錯的卡名對照表 `ALIASES`：冫冫丿山→溢流、奏嘕曲→奏鳴曲、旯起來→亮起來、飠欠血→飲血 | `augmentMatch.ts` |
| 6 | 同一排已有卡對上時，2–4 字的卡名差 1 個字也算（只差 1 的候選剛好一個才算）。候選名單仍只用這隻英雄 OP.GG 有的海克斯（使用者決定，不要改成全部） | `augmentMatch.ts` |
| 7 | 同一排有像卡名卻沒對上的字：存原始解析度截圖到 `ocr_miss\*.bmp`（同樣的字只存一次、留 30 張），perf.log 記 `augment_miss` | `ocr.rs` 的 `ocr_miss`、`Overlay.tsx` |

已經做過的：單元測試全過（cargo 49、vitest 100）；OP.GG 實際下載一次解析正常；用舊 perf.log 模擬新範圍和新比對（不是實測），範圍內文字 2574 → 360 行，106 排全是海克斯、沒有裝備，溢流等 4 張對上。

## 測之前

1. **如果在另一台電腦**：這些改動要先 commit、push 再 pull 下來。
2. 關掉正式版 Argus（開發版、正式版共用單一執行個體鎖）。
3. 讓開發版的 OP.GG 資料過期，才測得到第 2 項：把 `%APPDATA%\io.github.argus.dev\opgg\` 裡一半的 `mayhem_*.json` 修改時間改成 2 天前（只動 `.dev` 資料夾）。
   - 注意：Claude 的 shell 看到的 `%APPDATA%` 可能被 MSIX 虛擬化成舊副本，讀寫 Argus 資料一律走 `//localhost/C$/Users/user/AppData/Roaming/...`。
4. `cd app && npm run tauri dev` 開開發版（視窗標題有「（開發版）」）。

## 要測的

打 1–2 場**大亂鬥：混亂**（自訂沒有這個模式，海克斯相關只能打真的）。

| 項目 | 使用者做的 | 打完看什麼（`io.github.argus.dev\perf.log`） | 通過條件 |
|---|---|---|---|
| A. OP.GG 暫停 | 開啟後 1–2 分鐘內就排隊 | `opgg_refresh` 的時間和 `detail.paused`；`phase` 紀錄 | 進選角後的那輪是 `paused: true`；選角到結算之間沒有一輪是完整跑完的；回大廳後 10 分鐘內那輪把剩下的抓完（`opgg\` 檔案時間都變新） |
| B. 壓縮 | 打完等自動更新，或按「更新戰績」 | `import` | `ok: true`、`added >= 1`；跟以前比時間沒變慢 |
| C. 截圖範圍 | 照常選卡（3、7、11、15 級，重金屬地圖 18） | `augment_ocr` 的位置（`@x,y,h`）、`ocr_picked` 次數 | 每次選卡資訊列都有出來、位置對；`ocr_picked` 次數 = 選卡次數；`augment_ocr` 的 y 都在 0.37–0.44 |
| D. 商店 | 死掉時在泉水打開商店逛一下 | 死掉那段的 `augment_ocr` | 不會出現裝備名，也不會因為開商店一直截圖 |
| E. 泉水升級 | 遇到才算：復活後在泉水剛好升到選卡等級 | 那段的 `augment_ocr`、`ocr_picked` | 資訊列有出來；沒遇到就記「沒遇到」 |
| F. 讀錯存圖 | 不用做什麼 | `augment_miss`、`io.github.argus.dev\ocr_miss\` | 有的話：用 `OCR_BMP=<檔案> cargo test --lib ocr_bmp -- --ignored --nocapture` 比較縮 1 倍、2 倍讀出來的字，把固定的錯字補進 `ALIASES`，或改成 4K 不縮小 |

問使用者：

- 有沒有哪次選卡資訊列沒出來或少一張？大概幾級、哪隻英雄？
- 資訊列位置有沒有歪？
- 解析度和介面縮放是多少？如果不是 16:9，卡名可能超出範圍，這是第 3 項最大的風險。

## 測完

- 全部通過：commit；版本號照 CLAUDE.md 的清單改（目前 0.3.6，最新 commit 09cc498「level 21」也還沒發），發版前用正式版再打一場。
- 截圖範圍有問題：用 `augment_ocr` 實際的 y 調整 `AREA`，不要只放寬到原本的 30–50%（商店會回來）。
- 請朋友（網路差、可能不同解析度）用新版打一場，確認流量和辨識。

## 結果

（測完填）
