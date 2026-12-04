# 大亂鬥：混亂套路（mayhem-playbook）接進 Argus

mayhem-playbook 是另一個專案（Python，在我的電腦上每天 06:40 排程跑），整理「拿到哪張海克斯 → 走哪一套 → 出裝 → 下一張接什麼」。把它的結果接進 Argus，而且不用每天發新版。

## Decisions
- 程式和資料分開：playbook 每天把結果發成一份 JSON 放到網路上，Argus 自己定時去抓。只有顯示方式或資料格式改了才要發 Argus 新版。Why: 資料每天變，程式不會。Rejected: 把資料打包進 Argus，因為每天都得發版。
- 資料放 GitHub：Argus repo 的 `data` 孤兒分支（只放資料、沒有程式碼歷史），Argus 從 raw.githubusercontent.com 抓。Why: 免費、有 CDN、HTTPS，git 歷史就是每天的版本紀錄，不用另外架伺服器。Rejected: 另開 repo，因為多管一個 repo；release 附檔，因為每天建 release 會洗掉更新檢查要用的 latest。
- 發布在我的電腦上跑，接在現有排程之後：產生精簡版 `argus.json`，內容有變才 commit 並推上去。Why: 寫說明要用本機 Ollama，抓國服來源（aramkit.cn）要用 curl_cffi，換到 GitHub Actions 上都可能失敗。Rejected: 現在就搬到 GitHub Actions，先等這套跑穩再說。
- 精簡版只放 Argus 要用的欄位，不放圖示網址和 HTML，海克斯和英雄圖示由 Argus 自己的靜態資料提供。檔案帶 `schema`（整數）和 `generated`（產生時間）。
- 格式相容規則：只加欄位，不改、不刪舊欄位。要破壞相容就把 `schema` 加 1，Argus 看到比自己大的 `schema` 就沿用舊存檔，並顯示「請更新 Argus」，不硬解析。
- Argus 新增一個模組，做法跟 OP.GG 那份一樣：畫面一律先用本機存檔，背景在啟動時和每 24 小時（跟 OP.GG 一樣）帶 ETag 檢查一次，沒變就不下載；抓失敗就沿用舊檔，畫面標出資料產生時間。讀檔在背景執行緒做，不佔主執行緒。
- 海克斯 ID 沿用 CommunityDragon 的 ID：playbook 和 Argus 的靜態資料都來自 CommunityDragon，直接對應，不做名稱比對。開工前先實際比對一次（見 Todo）。
- 顯示位置有兩個：
  - 遊戲中：OCR 讀到三張卡後，在覆蓋層現有的 OP.GG 海克斯排名旁邊，標出這三張卡是「核心」或「別拿」，還有拿了會走哪一套、出裝順序。
  - 大亂鬥分頁：每隻英雄多一個「套路」區塊，內容同 playbook.html：套路名稱、目標、打法、開局卡、核心卡、後續接卡、出裝、別拿。
- 授權：Argus 目前只有我自己用，等同自用，不擋。哪天 Argus 要給別人用，要先重新檢查 ARAMKit 的使用條款和 AramHex 的 CC BY-NC。

## Acceptance criteria
- [ ] playbook 每天跑完後，`data` 分支有新的 `argus.json`；內容沒變的日子不會多出 commit。Verify by: 連跑兩次 `run.bat --render-only`，第二次 git log 沒有新 commit；看 playbook 的 run.log 有發布那一行。（2026-12-04：直接呼叫 publish 兩次，第二次「內容沒變，不發布」；還要看排程實際跑的那次）
- [x] 精簡版 gzip 後小於 600 KB。Verify by: 發布那一行 log 印出原始和 gzip 後的大小。（2026-12-04：926 KB，gzip 185 KB；GitHub 實際傳 196 KB）
- [ ] Argus 不用重裝就會拿到新資料。Verify by: 在 `data` 分支推一版改過 `generated` 的檔案，開著的 Argus 在下次檢查（或重開）後，畫面上的資料時間跟著變；perf.log 有 playbook 抓取的紀錄。
- [ ] 資料沒變時不重新下載。Verify by: 連續兩次檢查，第二次 perf.log 記的是 304（沒變）。（2026-12-04：`playbook::tests::live` 第二次回 Same，還沒在 App 的 perf.log 看到）
- [ ] 斷網或抓失敗時，照樣顯示舊資料並標出資料時間。Verify by: 擋掉 raw.githubusercontent.com 後重開 Argus，大亂鬥分頁照樣有套路。
- [x] `schema` 比 Argus 能處理的大時，不會壞也不會變空白，而是提示更新。Verify by: 單元測試餵 `schema: 99` 的檔案。（`newer_schema_keeps_old_file`）
- [x] 海克斯 ID 對得上：playbook 裡出現的海克斯 ID，至少 99% 在 Argus 的海克斯靜態資料裡找得到。Verify by: 單元測試或一次性比對腳本，印出對不上的清單。（2026-12-04：232 張全對上，名稱也完全一樣）
- [ ] 遊戲中 OCR 讀到三張卡後，覆蓋層標出核心、別拿，以及拿了之後的套路。Verify by: 實際打一場大亂鬥：混亂，選卡時截圖，對照 playbook.html 同一隻英雄。
- [ ] 大亂鬥分頁的英雄詳情有「套路」區塊，內容跟 playbook.html 同一隻英雄一致。Verify by: 挑 3 隻英雄（包含一隻還沒寫 AI 說明的）並排比對。

## Out of scope
- 不把 playbook 的 Python 程式搬進 Argus，也不在使用者電腦上跑分析。
- 不把 playbook 搬到 GitHub Actions（之後另外評估）。
- 不在 Argus 裡顯示兩兩組合、玩家投稿組合的完整頁面，先只做套路、核心、別拿、出裝。
- 不簽章資料檔：資料只當文字顯示，不執行，靠 HTTPS 和自己的 repo 就夠。

## Todo
- [x] 比對 playbook 的海克斯 ID 和 Argus 的海克斯靜態資料。
- [x] 定 `argus.json` 的格式（schema 1）。
- [x] playbook：產生 `argus.json`，有變才推到 `data` 分支，接在每天的排程後面。
- [x] Argus 後端：新增 playbook 模組（存檔、ETag、24 小時檢查、schema 檢查），提供讀取指令；輪詢檢查要照 perf.log 的規則只記慢的或失敗的。
- [x] Argus 前端：大亂鬥分頁的「套路」區塊。
- [x] Argus 前端：覆蓋層選卡時標出核心、別拿、套路。
- [ ] 實際打一場驗證，更新 `docs/機制說明.md` 的對外連線表。
