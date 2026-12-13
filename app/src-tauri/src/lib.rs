pub mod automation;
pub mod db;
pub mod import;
pub mod lcu;
pub mod live;
pub mod ocr;
#[cfg(windows)]
pub mod ocr_onnx;
pub mod opgg;
pub mod playbook;
pub mod perf;
pub mod sgp;
pub mod static_data;
pub mod tft;

use db::{Coverage, Db, Readers};
use lcu::Lcu;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use serde_json::value::RawValue;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

struct AppState {
    /// 寫入用（匯入、存時間軸）
    db: Mutex<Db>,
    /// 讀取用，好幾條可以同時查
    readers: Readers,
    lol_dir: PathBuf,
    data_dir: PathBuf,
    /// 同一時間只跑一個匯入，避免同時打太多 SGP。
    importing: tokio::sync::Mutex<()>,
    static_data: tokio::sync::OnceCell<Value>,
    settings: Mutex<automation::Settings>,
    auto_accept: Arc<AtomicBool>,
    overlay: Arc<live::Flags>,
    phase: Arc<Mutex<String>>,
    /// 用 PUUID 查過的名字，這次開著的期間不重查
    names: Mutex<std::collections::HashMap<String, Summoner>>,
}

type CmdResult<T> = Result<T, String>;

/// 讀資料庫的指令都丟到背景執行緒做：不會卡住畫面，而且多條讀取連線可以同時查。
async fn read_db<T: Send + 'static>(
    app: AppHandle,
    f: impl FnOnce(&Db) -> anyhow::Result<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let db = state.readers.get();
        f(&db)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)
}

fn err(e: anyhow::Error) -> String {
    format!("{e:#}")
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Summoner {
    puuid: String,
    #[serde(default)]
    game_name: String,
    #[serde(default)]
    tag_line: String,
}

#[derive(Serialize)]
struct Status {
    connected: bool,
    error: Option<String>,
    me: Option<Summoner>,
}

#[tauri::command]
async fn status(state: State<'_, AppState>) -> CmdResult<Status> {
    let lcu = match Lcu::connect(&state.lol_dir) {
        Ok(l) => l,
        Err(e) => return Ok(Status { connected: false, error: Some(err(e)), me: None }),
    };
    match lcu.get::<Summoner>("/lol-summoner/v1/current-summoner").await {
        Ok(me) => Ok(Status { connected: true, error: None, me: Some(me) }),
        Err(e) => Ok(Status { connected: false, error: Some(err(e)), me: None }),
    }
}

/// Riot ID（名字#標籤）→ 客戶端 PUUID。
#[tauri::command]
async fn lookup_player(state: State<'_, AppState>, riot_id: String) -> CmdResult<Summoner> {
    let (name, tag) = riot_id.rsplit_once('#').ok_or("Riot ID 格式：名字#標籤")?;
    let (name, tag) = (name.trim(), tag.trim());
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    let v: Value = lcu
        .get_query("/lol-summoner/v1/alias/lookup", &[("gameName", name), ("tagLine", tag)])
        .await
        .map_err(|_| format!("查無此玩家：{name}#{tag}"))?;
    let puuid = v.get("puuid").and_then(Value::as_str).filter(|s| !s.is_empty()).ok_or("查無此玩家")?;
    Ok(Summoner { puuid: puuid.to_owned(), game_name: name.to_owned(), tag_line: tag.to_owned() })
}

/// 匯入一個人的戰績（不給 puuid 就是自己），過程用 `import-progress` 事件回報。
/// `wait`：已經有匯入在跑時要排隊等（背景自動更新），還是直接回錯誤（手動按鈕）。
async fn run_import(app: &AppHandle, state: &AppState, puuid: Option<String>, wait: bool) -> anyhow::Result<import::Progress> {
    let _guard = if wait {
        state.importing.lock().await
    } else {
        state.importing.try_lock().map_err(|_| anyhow::anyhow!("已經有匯入在跑了"))?
    };
    let lcu = Lcu::connect(&state.lol_dir)?;
    let puuid = match puuid {
        Some(p) => p,
        None => lcu.get::<Summoner>("/lol-summoner/v1/current-summoner").await?.puuid,
    };
    let start = std::time::Instant::now();
    let r = async {
        let sgp = sgp::Sgp::new(&lcu).await?;
        import::run(&state.db, &lcu, &sgp, &puuid, |p| {
            let _ = app.emit("import-progress", p);
        })
        .await
    }
    .await;
    let detail = match &r {
        Ok(p) => serde_json::json!({ "fetched": p.fetched, "added": p.added, "background": wait }),
        Err(e) => serde_json::json!({ "error": format!("{e:#}"), "background": wait }),
    };
    perf::record("import", perf::ms_since(start), r.is_ok(), detail);
    r
}

#[tauri::command]
async fn import_history(app: AppHandle, state: State<'_, AppState>, puuid: Option<String>) -> CmdResult<import::Progress> {
    run_import(&app, &state, puuid, false).await.map_err(err)
}

/// 對局結束後自動更新自己的戰績。SGP 要過一陣子才有剛打完的那場，所以沒抓到新的就隔一段時間再試。
async fn import_after_game(app: AppHandle) {
    let state = app.state::<AppState>();
    for wait in [10, 20, 30, 60, 120, 240] {
        tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        match run_import(&app, &state, None, true).await {
            Ok(p) if p.added > 0 => {
                automation::log(&state.data_dir, &format!("自動更新戰績：新增 {} 場", p.added));
                return;
            }
            Ok(_) => {}
            Err(e) => automation::log(&state.data_dir, &format!("自動更新戰績失敗：{e:#}")),
        }
    }
    automation::log(&state.data_dir, "自動更新戰績：SGP 一直沒有新對局，放棄");
}

#[tauri::command]
async fn list_games(app: AppHandle, puuid: String, queues: Vec<i64>, offset: i64, limit: i64) -> CmdResult<Vec<Box<RawValue>>> {
    read_db(app, move |db| db.list_games(&puuid, &queues, offset, limit.clamp(1, 200))).await
}

/// 目前的遊戲流程階段（Lobby、Matchmaking、ReadyCheck、ChampSelect、InProgress…），客戶端沒開是空字串。
#[tauri::command]
fn gameflow_phase(state: State<'_, AppState>) -> String {
    state.phase.lock().unwrap().clone()
}

/// 這場對局的雙方名單（選角、載入、遊戲中都有）。原樣回傳 `gameData` 的
/// teamOne、teamTwo、playerChampionSelections，由前端分組。不在對局中回傳 null。
#[tauri::command]
async fn current_game(state: State<'_, AppState>) -> CmdResult<Option<Value>> {
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    let session: Value = match lcu.get("/lol-gameflow/v1/session").await {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let data = &session["gameData"];
    Ok(Some(serde_json::json!({
        "phase": session["phase"],
        "gameId": data["gameId"],
        "queueId": data["queue"]["id"],
        "gameMode": data["queue"]["gameMode"],
        "teamOne": data["teamOne"],
        "teamTwo": data["teamTwo"],
        "selections": data["playerChampionSelections"],
    })))
}

/// 選角畫面：板凳區的英雄、我隊每個人目前的英雄（可以交換）、我的 cellId、這場的佇列。不在選角回傳 null。
/// 佇列先看 gameflow 的 gameData，沒有再看 lobby：開客戶端後的第一把，選角時 gameflow 的 gameData 曾經是空的。
#[tauri::command]
async fn champ_select(state: State<'_, AppState>) -> CmdResult<Option<Value>> {
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    let s: Value = match lcu.get("/lol-champ-select/v1/session").await {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let flow: Value = lcu.get("/lol-gameflow/v1/session").await.unwrap_or(Value::Null);
    let mut queue_id = flow["gameData"]["queue"]["id"].as_i64().unwrap_or(0);
    let mut game_mode = flow["gameData"]["queue"]["gameMode"].as_str().unwrap_or("").to_string();
    if queue_id <= 0 {
        let lobby: Value = lcu.get("/lol-lobby/v2/lobby").await.unwrap_or(Value::Null);
        queue_id = lobby["gameConfig"]["queueId"].as_i64().unwrap_or(0);
        if game_mode.is_empty() {
            game_mode = lobby["gameConfig"]["gameMode"].as_str().unwrap_or("").to_string();
        }
    }
    let bench: Vec<&Value> = s["benchChampions"].as_array().map(|a| a.iter().map(|b| &b["championId"]).collect()).unwrap_or_default();
    let team: Vec<Value> = s["myTeam"]
        .as_array()
        .map(|a| a.iter().map(|p| serde_json::json!({ "cellId": p["cellId"], "championId": p["championId"] })).collect())
        .unwrap_or_default();
    Ok(Some(serde_json::json!({
        "localCellId": s["localPlayerCellId"],
        "bench": bench,
        "team": team,
        "queueId": queue_id,
        "gameMode": game_mode,
        "benchEnabled": s["benchEnabled"],
    })))
}

/// 用客戶端 PUUID 查名字（名單裡名稱被隱藏時用）。
#[tauri::command]
async fn summoner_by_puuid(state: State<'_, AppState>, puuid: String) -> CmdResult<Summoner> {
    if puuid.is_empty() || !puuid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("PUUID 格式不對".into());
    }
    if let Some(s) = state.names.lock().unwrap().get(&puuid) {
        return Ok(s.clone());
    }
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    let s: Summoner = lcu.get(&format!("/lol-summoner/v2/summoners/puuid/{puuid}")).await.map_err(err)?;
    if !s.game_name.is_empty() {
        state.names.lock().unwrap().insert(puuid, s.clone());
    }
    Ok(s)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> automation::Settings {
    state.settings.lock().unwrap().clone()
}

#[tauri::command]
fn set_auto_accept(state: State<'_, AppState>, enabled: bool) -> CmdResult<automation::Settings> {
    let mut s = state.settings.lock().unwrap();
    s.auto_accept = enabled;
    state.auto_accept.store(enabled, Ordering::Relaxed);
    automation::save_settings(&state.data_dir.join("settings.json"), &s).map_err(|e| e.to_string())?;
    automation::log(&state.data_dir, if enabled { "自動接受：開" } else { "自動接受：關" });
    Ok(s.clone())
}

#[tauri::command]
fn set_overlay(app: AppHandle, state: State<'_, AppState>, part: String, enabled: bool) -> CmdResult<automation::Settings> {
    let mut s = state.settings.lock().unwrap();
    match part.as_str() {
        "augment" => s.overlay_augment = enabled,
        "skill" => s.overlay_skill = enabled,
        "build" => s.overlay_build = enabled,
        "rank" => s.overlay_rank = enabled,
        _ => return Err(format!("不認得的覆蓋層：{part}")),
    }
    state.overlay.set(&s);
    automation::save_settings(&state.data_dir.join("settings.json"), &s).map_err(|e| e.to_string())?;
    let _ = app.emit_to(live::LABEL, "overlay-settings", s.clone()); // 覆蓋層馬上跟著藏 / 顯示
    Ok(s.clone())
}

/// 手動接受 / 拒絕這次的對戰確認（例如自動接受後反悔）。
#[tauri::command]
async fn ready_check(state: State<'_, AppState>, accept: bool) -> CmdResult<()> {
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    let action = if accept { "accept" } else { "decline" };
    lcu.post(&format!("/lol-matchmaking/v1/ready-check/{action}")).await.map_err(err)?;
    automation::log(&state.data_dir, if accept { "手動接受對戰" } else { "手動拒絕對戰" });
    Ok(())
}

/// 「最近遇過」：每個人跟我以前同場的對局（全部，次數才不會被截斷）。
#[tauri::command]
async fn encounters(app: AppHandle, me: String, others: Vec<String>) -> CmdResult<std::collections::HashMap<String, Vec<db::Encounter>>> {
    read_db(app, move |db| {
        others.into_iter().filter(|o| o != &me).map(|o| db.encounters(&me, &o, 5000).map(|e| (o, e))).collect()
    })
    .await
}

#[derive(Serialize)]
struct Record {
    games: i64,
    wins: i64,
}

/// 整體戰績（場數、勝場），可以篩模式。
#[tauri::command]
async fn record(app: AppHandle, puuid: String, queues: Vec<i64>) -> CmdResult<Record> {
    let (games, wins) = read_db(app, move |db| db.record(&puuid, &queues)).await?;
    Ok(Record { games, wins })
}

/// 「雙排」「最近遇過」頁：跟我同場過至少 2 場的人。
#[tauri::command]
async fn people(app: AppHandle, me: String) -> CmdResult<Vec<db::Person>> {
    read_db(app, move |db| db.people(&me, 2)).await
}

#[derive(Serialize)]
struct BaselineRows {
    /// 這批最後一場的編號，下次帶進 `after` 只拿更新的
    last: i64,
    rows: Vec<Box<RawValue>>,
}

/// 戰犯基準資料：只給編號大於 `after` 的對局（前端已經有的不重傳）。
#[tauri::command]
async fn baseline_rows(app: AppHandle, after: Option<i64>) -> CmdResult<BaselineRows> {
    let (last, rows) = read_db(app, move |db| db.baseline_rows(after.unwrap_or(0))).await?;
    Ok(BaselineRows { last, rows })
}

#[tauri::command]
async fn compact_games(app: AppHandle, puuid: String, queues: Vec<i64>) -> CmdResult<Vec<Box<RawValue>>> {
    read_db(app, move |db| db.compact_games(&puuid, &queues)).await
}

#[derive(Serialize)]
struct QueueCount {
    queue_id: i64,
    game_mode: String,
    count: i64,
}

#[tauri::command]
async fn queue_counts(app: AppHandle, puuid: String) -> CmdResult<Vec<QueueCount>> {
    let rows = read_db(app, move |db| db.queue_counts(&puuid)).await?;
    Ok(rows.into_iter().map(|(queue_id, game_mode, count)| QueueCount { queue_id, game_mode, count }).collect())
}

#[tauri::command]
async fn static_data(state: State<'_, AppState>) -> CmdResult<Value> {
    let dir = state.data_dir.join("static");
    state.static_data.get_or_try_init(|| static_data::load(&dir)).await.cloned().map_err(err)
}

/// 聯盟戰棋的套路清單和合成公式（OP.GG + MetaTFT）。12 小時內用存檔；`force` 重抓。
#[tauri::command]
async fn tft_data(state: State<'_, AppState>, force: Option<bool>) -> CmdResult<Value> {
    tft::load(&state.data_dir.join("tft"), force.unwrap_or(false)).await.map_err(err)
}

/// 聯盟戰棋某一套的詳細（OP.GG）：站位、變化、裝備優先度、營運。
#[tauri::command]
async fn tft_detail(state: State<'_, AppState>, id: String, force: Option<bool>) -> CmdResult<Value> {
    tft::detail(&state.data_dir.join("tft"), &id, force.unwrap_or(false)).await.map_err(err)
}

/// 聯盟戰棋海克斯分級、各套路推薦海克斯（MetaTFT）。
#[tauri::command]
async fn tft_augments(state: State<'_, AppState>, force: Option<bool>) -> CmdResult<Value> {
    tft::augments(&state.data_dir.join("tft"), force.unwrap_or(false)).await.map_err(err)
}

/// 大亂鬥大混亂的英雄評級（OP.GG）。有存檔就用存檔，更新交給背景的 `opgg::refresh_loop`。
#[tauri::command]
async fn mayhem_list(state: State<'_, AppState>) -> CmdResult<Value> {
    opgg::tier_list(&state.data_dir.join("opgg"), false).await.map_err(err)
}

/// 大亂鬥大混亂某隻英雄的出裝（OP.GG）。`key` 是 OP.GG 的英雄代號，例如 twistedfate。
#[tauri::command]
async fn mayhem_build(state: State<'_, AppState>, key: String) -> CmdResult<Value> {
    opgg::build(&state.data_dir.join("opgg"), &key, false).await.map_err(err)
}

/// 大亂鬥：混亂的套路（mayhem-playbook 每天發布）。只讀存檔，更新交給背景的 `playbook::refresh_loop`。
/// 檔案約 1 MB，在背景執行緒解析，不卡主執行緒。
#[tauri::command]
async fn playbook(state: State<'_, AppState>) -> CmdResult<Value> {
    let dir = state.data_dir.join("playbook");
    tauri::async_runtime::spawn_blocking(move || playbook::load(&dir)).await.map_err(|e| e.to_string())?.map_err(err)
}

/// 客戶端的官方繁中佇列名稱和地圖名稱（地圖會因造型不同而換名字，例如屠戮大橋）。
/// 有連線就從客戶端抓並存檔，沒連線就用上次存的。
#[tauri::command]
async fn client_names(state: State<'_, AppState>) -> CmdResult<Value> {
    let path = state.data_dir.join("client_names.json");
    let fetched = async {
        let lcu = Lcu::connect(&state.lol_dir)?;
        let queues: Vec<Value> = lcu.get("/lol-game-queues/v1/queues").await?;
        let maps: Vec<Value> = lcu.get("/lol-maps/v2/maps").await?;
        let queues: serde_json::Map<String, Value> = queues
            .iter()
            .filter_map(|q| {
                let name = q.get("description").or(q.get("name"))?.as_str().filter(|s| !s.is_empty())?;
                Some((q.get("id")?.to_string(), Value::from(name)))
            })
            .collect();
        let maps: Vec<Value> = maps
            .iter()
            .map(|m| serde_json::json!({"id": m["id"], "gameMode": m["gameMode"], "mutator": m["gameMutator"], "name": m["name"]}))
            .collect();
        anyhow::Ok(serde_json::json!({"queues": queues, "maps": maps}))
    }
    .await;
    match fetched {
        Ok(v) => {
            let _ = std::fs::write(&path, v.to_string());
            Ok(v)
        }
        Err(e) => match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
            Err(_) => Err(err(e)),
        },
    }
}

#[tauri::command]
async fn coverage(app: AppHandle, puuid: String) -> CmdResult<Coverage> {
    read_db(app, move |db| db.coverage(&puuid)).await
}

/// 單場時間軸：本機有就用本機的，沒有才打 SGP。
#[tauri::command]
async fn timeline(app: AppHandle, state: State<'_, AppState>, match_id: String) -> CmdResult<Value> {
    let id = match_id.clone();
    if let Some(t) = read_db(app, move |db| db.timeline(&id)).await? {
        return Ok(t);
    }
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    let t = perf::timed("timeline_sgp", Value::Null, async {
        let sgp = sgp::Sgp::new(&lcu).await?;
        sgp.timeline(&lcu, &match_id).await
    })
    .await
    .map_err(err)?;
    state.db.lock().unwrap().save_timeline(&match_id, &t).map_err(err)?;
    Ok(t)
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// 開發版（tauri dev）用自己的資料夾 `io.github.argus.dev`，不會改到正式版的資料。
/// 第一次開啟時從正式版複製一份資料庫和設定過去，之後兩邊各自獨立。
fn data_dir(app: &tauri::App) -> tauri::Result<PathBuf> {
    let prod = app.path().app_data_dir()?;
    if !cfg!(debug_assertions) {
        return Ok(prod);
    }
    let name = prod.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let dev = prod.with_file_name(format!("{name}.dev"));
    if !dev.join("argus.db").exists() && prod.join("argus.db").exists() {
        let _ = std::fs::create_dir_all(&dev);
        // VACUUM INTO：正式版開著也能複製出一份完整、一致的資料庫
        let copied = rusqlite::Connection::open(prod.join("argus.db"))
            .and_then(|c| c.execute("VACUUM INTO ?1", [dev.join("argus.db").to_string_lossy()]));
        if let Err(e) = copied {
            eprintln!("複製正式版資料庫失敗，開發版從空的開始：{e}");
        }
        for f in ["settings.json", "client_names.json"] {
            let _ = std::fs::copy(prod.join(f), dev.join(f));
        }
    }
    Ok(dev)
}

/// 視窗和系統匣上的名稱：開發版加註，才分得出是哪一個。
const TITLE: &str = if cfg!(debug_assertions) { "Argus（開發版）" } else { "Argus" };

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "顯示", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "結束", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip(TITLE).menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, e| match e.id.as_ref() {
        "show" => show_main(app),
        "quit" => app.exit(0),
        _ => {}
    })
    .on_tray_icon_event(|tray, e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            show_main(tray.app_handle());
        }
    })
    .build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // 一次只能開一個（正式版、開發版都算）：再開一次只會把已經開著的那個叫出來
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = data_dir(app)?;
            let _ = std::fs::create_dir_all(&dir);
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_title(TITLE);
            }
            perf::init(&dir);
            perf::record("app_start", 0.0, true, serde_json::json!({ "version": app.package_info().version.to_string() }));
            let db = Db::open(&dir.join("argus.db")).map_err(|e| e.to_string())?;
            let readers = Readers::open(&dir.join("argus.db"), 4).map_err(|e| e.to_string())?;
            let lol_dir = std::env::var("LOL_DIR").map(PathBuf::from).unwrap_or_else(|_| lcu::DEFAULT_LOL_DIR.into());
            let settings = automation::load_settings(&dir.join("settings.json"));
            let auto_accept = Arc::new(AtomicBool::new(settings.auto_accept));
            let phase = Arc::new(Mutex::new(String::new()));
            let handle = app.handle().clone();
            let on_game_end = move || {
                tauri::async_runtime::spawn(import_after_game(handle.clone()));
            };
            automation::spawn(app.handle().clone(), lol_dir.clone(), dir.clone(), auto_accept.clone(), phase.clone(), on_game_end);
            let overlay = Arc::new(live::Flags::default());
            overlay.set(&settings);
            live::create_window(app.handle())?;
            live::spawn(app.handle().clone(), phase.clone(), overlay.clone(), dir.clone());
            live::spawn_hover(app.handle().clone());
            ocr::spawn(app.handle().clone(), dir.clone());
            let handle = app.handle().clone();
            let in_game = phase.clone();
            tauri::async_runtime::spawn(opgg::refresh_loop(
                dir.join("opgg"),
                move |key| {
                    let _ = handle.emit("mayhem-updated", key);
                },
                move || opgg::busy_phase(&in_game.lock().unwrap()),
            ));
            let handle = app.handle().clone();
            let in_game = phase.clone();
            tauri::async_runtime::spawn(playbook::refresh_loop(
                dir.join("playbook"),
                move || {
                    let _ = handle.emit("playbook-updated", ());
                },
                move || opgg::busy_phase(&in_game.lock().unwrap()),
            ));
            app.manage(AppState {
                db: Mutex::new(db),
                readers,
                lol_dir,
                data_dir: dir,
                importing: tokio::sync::Mutex::new(()),
                static_data: tokio::sync::OnceCell::new(),
                settings: Mutex::new(settings),
                auto_accept,
                overlay,
                phase,
                names: Mutex::new(Default::default()),
            });
            setup_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // 關視窗 = 縮到系統匣，背景功能照常跑；要結束從系統匣選「結束」
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            status,
            lookup_player,
            import_history,
            list_games,
            queue_counts,
            compact_games,
            baseline_rows,
            encounters,
            record,
            people,
            static_data,
            tft_data,
            tft_detail,
            tft_augments,
            mayhem_list,
            mayhem_build,
            playbook,
            client_names,
            gameflow_phase,
            current_game,
            champ_select,
            summoner_by_puuid,
            get_settings,
            set_auto_accept,
            set_overlay,
            live::overlay_regions,
            live::overlay_pong,
            ocr::ocr_burst,
            ocr::ocr_picked,
            ocr::export_ocr_log,
            perf::perf_log,
            ready_check,
            coverage,
            timeline
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
