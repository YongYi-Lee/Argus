pub mod automation;
pub mod db;
pub mod import;
pub mod lcu;
pub mod opgg;
pub mod sgp;
pub mod static_data;

use db::{Coverage, Db};
use lcu::Lcu;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

struct AppState {
    db: Mutex<Db>,
    lol_dir: PathBuf,
    data_dir: PathBuf,
    /// 同一時間只跑一個匯入，避免同時打太多 SGP。
    importing: tokio::sync::Mutex<()>,
    static_data: tokio::sync::OnceCell<Value>,
    settings: Mutex<automation::Settings>,
    auto_accept: Arc<AtomicBool>,
    phase: Arc<Mutex<String>>,
}

type CmdResult<T> = Result<T, String>;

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
    let sgp = sgp::Sgp::new(&lcu).await?;
    import::run(&state.db, &lcu, &sgp, &puuid, |p| {
        let _ = app.emit("import-progress", p);
    })
    .await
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
fn list_games(state: State<'_, AppState>, puuid: String, queues: Vec<i64>, offset: i64, limit: i64) -> CmdResult<Vec<Value>> {
    state.db.lock().unwrap().list_games(&puuid, &queues, offset, limit.clamp(1, 200)).map_err(err)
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
        "teamOne": data["teamOne"],
        "teamTwo": data["teamTwo"],
        "selections": data["playerChampionSelections"],
    })))
}

/// 用客戶端 PUUID 查名字（名單裡名稱被隱藏時用）。
#[tauri::command]
async fn summoner_by_puuid(state: State<'_, AppState>, puuid: String) -> CmdResult<Summoner> {
    if puuid.is_empty() || !puuid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("PUUID 格式不對".into());
    }
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    lcu.get(&format!("/lol-summoner/v2/summoners/puuid/{puuid}")).await.map_err(err)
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
fn encounters(state: State<'_, AppState>, me: String, others: Vec<String>) -> CmdResult<std::collections::HashMap<String, Vec<db::Encounter>>> {
    let db = state.db.lock().unwrap();
    others
        .into_iter()
        .filter(|o| o != &me)
        .map(|o| db.encounters(&me, &o, 5000).map(|e| (o, e)).map_err(err))
        .collect()
}

#[derive(Serialize)]
struct Record {
    games: i64,
    wins: i64,
}

/// 整體戰績（場數、勝場），可以篩模式。
#[tauri::command]
fn record(state: State<'_, AppState>, puuid: String, queues: Vec<i64>) -> CmdResult<Record> {
    let (games, wins) = state.db.lock().unwrap().record(&puuid, &queues).map_err(err)?;
    Ok(Record { games, wins })
}

/// 「雙排」「最近遇過」頁：跟我同場過至少 2 場的人。
#[tauri::command]
fn people(state: State<'_, AppState>, me: String) -> CmdResult<Vec<db::Person>> {
    state.db.lock().unwrap().people(&me, 2).map_err(err)
}

#[tauri::command]
fn baseline_rows(state: State<'_, AppState>) -> CmdResult<Vec<Value>> {
    state.db.lock().unwrap().baseline_rows().map_err(err)
}

#[tauri::command]
fn compact_games(state: State<'_, AppState>, puuid: String, queues: Vec<i64>) -> CmdResult<Vec<Value>> {
    state.db.lock().unwrap().compact_games(&puuid, &queues).map_err(err)
}

#[derive(Serialize)]
struct QueueCount {
    queue_id: i64,
    game_mode: String,
    count: i64,
}

#[tauri::command]
fn queue_counts(state: State<'_, AppState>, puuid: String) -> CmdResult<Vec<QueueCount>> {
    let rows = state.db.lock().unwrap().queue_counts(&puuid).map_err(err)?;
    Ok(rows.into_iter().map(|(queue_id, game_mode, count)| QueueCount { queue_id, game_mode, count }).collect())
}

#[tauri::command]
async fn static_data(state: State<'_, AppState>) -> CmdResult<Value> {
    let dir = state.data_dir.join("static");
    state.static_data.get_or_try_init(|| static_data::load(&dir)).await.cloned().map_err(err)
}

/// 大亂鬥大混亂的英雄評級（OP.GG）。
#[tauri::command]
async fn mayhem_list(state: State<'_, AppState>, force: bool) -> CmdResult<Value> {
    opgg::tier_list(&state.data_dir.join("opgg"), force).await.map_err(err)
}

/// 大亂鬥大混亂某隻英雄的出裝（OP.GG）。`key` 是 OP.GG 的英雄代號，例如 twistedfate。
#[tauri::command]
async fn mayhem_build(state: State<'_, AppState>, key: String, force: bool) -> CmdResult<Value> {
    opgg::build(&state.data_dir.join("opgg"), &key, force).await.map_err(err)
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
fn coverage(state: State<'_, AppState>, puuid: String) -> CmdResult<Coverage> {
    state.db.lock().unwrap().coverage(&puuid).map_err(err)
}

/// 單場時間軸：本機有就用本機的，沒有才打 SGP。
#[tauri::command]
async fn timeline(state: State<'_, AppState>, match_id: String) -> CmdResult<Value> {
    if let Some(t) = state.db.lock().unwrap().timeline(&match_id).map_err(err)? {
        return Ok(t);
    }
    let lcu = Lcu::connect(&state.lol_dir).map_err(err)?;
    let sgp = sgp::Sgp::new(&lcu).await.map_err(err)?;
    let t = sgp.timeline(&lcu, &match_id).await.map_err(err)?;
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

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "顯示", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "結束", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main").tooltip("Argus").menu(&menu).show_menu_on_left_click(false);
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
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let db = Db::open(&dir.join("argus.db")).map_err(|e| e.to_string())?;
            let lol_dir = std::env::var("LOL_DIR").map(PathBuf::from).unwrap_or_else(|_| lcu::DEFAULT_LOL_DIR.into());
            let settings = automation::load_settings(&dir.join("settings.json"));
            let auto_accept = Arc::new(AtomicBool::new(settings.auto_accept));
            let phase = Arc::new(Mutex::new(String::new()));
            let handle = app.handle().clone();
            let on_game_end = move || {
                tauri::async_runtime::spawn(import_after_game(handle.clone()));
            };
            automation::spawn(app.handle().clone(), lol_dir.clone(), dir.clone(), auto_accept.clone(), phase.clone(), on_game_end);
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(opgg::refresh_loop(dir.join("opgg"), move |key| {
                let _ = handle.emit("mayhem-updated", key);
            }));
            app.manage(AppState {
                db: Mutex::new(db),
                lol_dir,
                data_dir: dir,
                importing: tokio::sync::Mutex::new(()),
                static_data: tokio::sync::OnceCell::new(),
                settings: Mutex::new(settings),
                auto_accept,
                phase,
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
            mayhem_list,
            mayhem_build,
            client_names,
            gameflow_phase,
            current_game,
            summoner_by_puuid,
            get_settings,
            set_auto_accept,
            ready_check,
            coverage,
            timeline
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
