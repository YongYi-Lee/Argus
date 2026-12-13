//! 遊戲中覆蓋層：遊戲進行時每秒讀一次 Live Client Data API（遊戲本身開在 127.0.0.1:2999 的唯讀 API），
//! 把資料丟給覆蓋視窗，並讓覆蓋視窗貼著遊戲視窗。覆蓋視窗是透明、置頂、滑鼠穿透的一般視窗，不碰遊戲行程；
//! 只有滑鼠在面板上時才接收滑鼠，讓面板可以直接拖。
//! 遊戲要開「無邊框」或「視窗」模式，獨佔全螢幕時覆蓋層會被蓋掉。

use serde_json::Value;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindowBuilder};

const URL: &str = "https://127.0.0.1:2999/liveclientdata/allgamedata";
pub const LABEL: &str = "overlay";
const TICK: Duration = Duration::from_secs(1);

/// 覆蓋層上面板的位置 [x, y, 寬, 高]（CSS 像素，相對覆蓋視窗左上角），由前端回報。
/// 滑鼠移到面板上時覆蓋層才接收滑鼠（可以直接拖），其他地方照樣穿透到遊戲。
static REGIONS: Mutex<Vec<[f64; 4]>> = Mutex::new(Vec::new());
const HOVER_TICK: Duration = Duration::from_millis(30);

/// 覆蓋層顯示中時的左上角（螢幕實體像素）、顯示縮放和視窗代碼；藏起來時是 None。
/// 由每秒一次的主迴圈在擺放視窗時順手記下，滑鼠判斷直接讀，不用再去問視窗。
#[derive(Clone, Copy)]
struct Geom {
    x: i32,
    y: i32,
    scale: f64,
    hwnd: isize,
}
static GEOM: Mutex<Option<Geom>> = Mutex::new(None);

/// 覆蓋層三個部分的開關（設定檔的鏡像，背景迴圈直接讀）。
#[derive(Default)]
pub struct Flags {
    augment: AtomicBool,
    skill: AtomicBool,
    build: AtomicBool,
    rank: AtomicBool,
}

impl Flags {
    pub fn set(&self, s: &crate::automation::Settings) {
        self.augment.store(s.overlay_augment, Ordering::Relaxed);
        self.skill.store(s.overlay_skill, Ordering::Relaxed);
        self.build.store(s.overlay_build, Ordering::Relaxed);
        self.rank.store(s.overlay_rank, Ordering::Relaxed);
    }

    fn any(&self) -> bool {
        [&self.augment, &self.skill, &self.build, &self.rank].iter().any(|f| f.load(Ordering::Relaxed))
    }
}

#[tauri::command]
pub fn overlay_regions(rects: Vec<[f64; 4]>) {
    *REGIONS.lock().unwrap() = rects;
}

/// 滑鼠在螢幕上的位置（實體像素）和左鍵是否按著。
#[cfg(windows)]
fn cursor() -> Option<(i32, i32, bool)> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p).ok()?;
        Some((p.x, p.y, GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0))
    }
}

#[cfg(not(windows))]
fn cursor() -> Option<(i32, i32, bool)> {
    None
}

/// 拖完把前景還給遊戲，鍵盤操作才不會卡在覆蓋層。
#[cfg(windows)]
fn refocus_game(overlay: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetForegroundWindow, SetForegroundWindow};
    use windows::core::{PCWSTR, w};
    unsafe {
        if GetForegroundWindow() != HWND(overlay as _) {
            return;
        }
        if let Ok(game) = FindWindowW(w!("RiotWindowClass"), PCWSTR::null()) {
            let _ = SetForegroundWindow(game);
        }
    }
}

#[cfg(not(windows))]
fn refocus_game(_: isize) {}

/// 覆蓋層顯示中才每 30 毫秒看滑鼠在不在面板上，決定要不要穿透；拖曳中（左鍵按著）不放掉。
/// 藏起來時只每秒看一次有沒有顯示，完全不問滑鼠。
pub fn spawn_hover(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut grab = false;
        let mut was_down = false;
        loop {
            let geom = *GEOM.lock().unwrap();
            tokio::time::sleep(if geom.is_some() || grab { HOVER_TICK } else { TICK }).await;
            let want = match (geom, cursor()) {
                (Some(g), Some((cx, cy, down))) => {
                    // 左鍵剛按下：把位置（佔遊戲畫面比例）告訴覆蓋層，點在海克斯卡上（選卡、重骰）資訊列就馬上收掉
                    if down && !was_down {
                        if let Some((gx, gy, gw, gh)) = *crate::ocr::RECT.lock().unwrap() {
                            let p = [(cx - gx) as f64 / gw as f64, (cy - gy) as f64 / gh as f64, crate::ocr::now_ms()];
                            let _ = app.emit_to(LABEL, "overlay-click", p);
                        }
                    }
                    was_down = down;
                    let (x, y) = ((cx - g.x) as f64 / g.scale, (cy - g.y) as f64 / g.scale);
                    let over = REGIONS.lock().unwrap().iter().any(|r| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]);
                    over || (grab && down)
                }
                _ => false,
            };
            if want == grab {
                continue;
            }
            grab = want;
            if let Some(win) = app.get_webview_window(LABEL) {
                let _ = win.set_ignore_cursor_events(!grab);
            }
            if let (false, Some(g)) = (grab, geom) {
                refocus_game(g.hwnd);
            }
        }
    });
}

/// 覆蓋層最後一次回應 overlay-ping 的時間（now_ms）。
/// 曾經發生過：Argus 開了 7 天，覆蓋層的網頁整個停掉（後端照常讀到卡，畫面什麼都沒有，切開關也沒用），
/// 重開 Argus 才好。所以顯示中每 PING_EVERY_MS 問一次，超過 DEAD_AFTER_MS 沒回就把視窗砍掉重建。
static PONG: AtomicU64 = AtomicU64::new(0);
const PING_EVERY_MS: f64 = 5_000.0;
const DEAD_AFTER_MS: f64 = 20_000.0;
/// 主迴圈兩圈之間隔超過這麼久 = 電腦睡眠過（記一筆，查覆蓋層壞掉是不是睡眠喚醒造成的）。
const WAKE_GAP: Duration = Duration::from_secs(30);

/// 覆蓋層回應 overlay-ping。
#[tauri::command]
pub fn overlay_pong() {
    PONG.store(crate::ocr::now_ms() as u64, Ordering::Relaxed);
}

pub fn create_window(app: &AppHandle) -> tauri::Result<()> {
    let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("overlay.html".into()))
        .title("Argus Overlay")
        .transparent(true)
        // WebView2 預設底色是白的，網頁還沒畫出來前那一下會閃白；設成全透明
        .background_color(tauri::window::Color(0, 0, 0, 0))
        .decorations(false)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .focused(false)
        .visible(false)
        .build()?;
    w.set_ignore_cursor_events(true)?;
    if let Ok(h) = w.hwnd() {
        crate::ocr::exclude_from_capture(h.0 as isize); // 海克斯辨識截圖時不要截到覆蓋層自己
    }
    Ok(())
}

/// 遊戲視窗內容區在螢幕上的位置和大小（實體像素）。只在遊戲視窗是前景時回傳，
/// 切到別的程式時覆蓋層就藏起來，不會蓋在桌面上。
#[cfg(windows)]
fn game_rect(overlay: isize) -> Option<(i32, i32, u32, u32)> {
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetClientRect, GetForegroundWindow, IsIconic};
    use windows::core::{PCWSTR, w};
    unsafe {
        let hwnd = FindWindowW(w!("RiotWindowClass"), PCWSTR::null()).ok()?;
        if IsIconic(hwnd).as_bool() {
            return None;
        }
        let fg = GetForegroundWindow();
        if fg != hwnd && fg != HWND(overlay as _) {
            return None;
        }
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r).ok()?;
        let mut p = POINT::default();
        if !ClientToScreen(hwnd, &mut p).as_bool() {
            return None;
        }
        let (w, h) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        (w > 0 && h > 0).then_some((p.x, p.y, w, h))
    }
}

#[cfg(not(windows))]
fn game_rect(_: isize) -> Option<(i32, i32, u32, u32)> {
    None
}

/// 遊戲中的原始資料存檔（除錯用，看 API 到底給了什麼）：每場一個資料夾 live/<開始時間>/，
/// 遊戲時間每 60 秒存一份，API 沒回應時（遊戲結束、斷線）再存最後一份 last.json。只留最近 KEEP_GAMES 場。
const SNAPSHOT_EVERY: f64 = 60.0;
const KEEP_GAMES: usize = 10;

#[derive(Default)]
struct Recorder {
    root: PathBuf,
    dir: Option<PathBuf>,
    last_saved: f64,
    last_time: f64,
    latest: Option<Value>,
}

impl Recorder {
    fn on_data(&mut self, d: &Value) {
        let t = d["gameData"]["gameTime"].as_f64().unwrap_or(0.0);
        // 第一次看到、或遊戲時間倒退（新的一場）就開新資料夾
        if self.dir.is_none() || t + 5.0 < self.last_time {
            let dir = self.root.join(chrono::Local::now().format("%Y%m%d-%H%M%S").to_string());
            let _ = std::fs::create_dir_all(&dir);
            prune(&self.root, KEEP_GAMES);
            self.dir = Some(dir);
            self.last_saved = f64::NEG_INFINITY;
        }
        self.last_time = t;
        if t - self.last_saved >= SNAPSHOT_EVERY {
            self.last_saved = t;
            let s = t.max(0.0) as u64;
            self.write(&format!("{:02}m{:02}s.json", s / 60, s % 60), d);
        }
        self.latest = Some(d.clone());
    }

    fn on_gone(&mut self) {
        if let Some(d) = self.latest.take() {
            self.write("last.json", &d);
        }
    }

    fn write(&self, file: &str, d: &Value) {
        let Some(dir) = &self.dir else { return };
        let start = Instant::now();
        let ok = serde_json::to_vec_pretty(d).is_ok_and(|b| std::fs::write(dir.join(file), b).is_ok());
        crate::perf::record("live_snapshot", crate::perf::ms_since(start), ok, serde_json::json!({ "file": file }));
    }
}

fn prune(root: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    dirs.sort(); // 名稱是時間，照字串排就是照時間
    let n = dirs.len().saturating_sub(keep);
    for d in &dirs[..n] {
        let _ = std::fs::remove_dir_all(d);
    }
}

/// 每秒讀一次 API，逐筆記太多；每分鐘彙總一筆（次數、失敗、平均、最慢）。
struct PollStats {
    since: Instant,
    polls: u32,
    fails: u32,
    total_ms: f64,
    max_ms: f64,
}

impl PollStats {
    fn new() -> Self {
        Self { since: Instant::now(), polls: 0, fails: 0, total_ms: 0.0, max_ms: 0.0 }
    }

    fn add(&mut self, ms: f64, ok: bool) {
        self.polls += 1;
        self.fails += u32::from(!ok);
        self.total_ms += ms;
        self.max_ms = self.max_ms.max(ms);
        if self.since.elapsed() >= Duration::from_secs(60) {
            let avg = self.total_ms / f64::from(self.polls);
            let r1 = |x: f64| (x * 10.0).round() / 10.0;
            let detail = serde_json::json!({ "polls": self.polls, "fails": self.fails, "max_ms": r1(self.max_ms) });
            crate::perf::record("live_poll", avg, self.fails < self.polls, detail);
            *self = Self::new();
        }
    }
}

/// 自己是不是死了：activePlayer 沒有這個欄位，要用 riotId 到 allPlayers 找自己。
fn is_dead(d: &Value) -> bool {
    let me = &d["activePlayer"]["riotId"];
    d["allPlayers"]
        .as_array()
        .and_then(|ps| ps.iter().find(|p| &p["riotId"] == me))
        .is_some_and(|p| p["isDead"].as_bool() == Some(true))
}

/// 只在遊戲中（客戶端階段 InProgress / Reconnect）讀 API，其他時候什麼都不做。
pub fn spawn(app: AppHandle, phase: Arc<Mutex<String>>, enabled: Arc<Flags>, data_dir: PathBuf) {
    tauri::async_runtime::spawn(async move {
        let http = reqwest::Client::builder()
            .danger_accept_invalid_certs(true) // 遊戲用自簽憑證，只連 127.0.0.1
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .expect("http client");
        let mut shown = false;
        let mut rec = Recorder { root: data_dir.join("live"), ..Default::default() };
        let mut stats = PollStats::new();
        let mut last_ping = 0.0;
        let mut recreating = false;
        let mut last_tick = std::time::SystemTime::now();
        loop {
            tokio::time::sleep(TICK).await;
            // 牆上時間：睡眠時 tokio 的計時會停，牆上時間不會
            let tick = std::time::SystemTime::now();
            if let Ok(gap) = tick.duration_since(last_tick) {
                if gap > WAKE_GAP {
                    crate::perf::record("wake", 0.0, true, serde_json::json!({ "gap_s": gap.as_secs() }));
                }
            }
            last_tick = tick;
            let Some(win) = app.get_webview_window(LABEL) else {
                // 上一圈砍掉了沒反應的覆蓋層，等它真的關掉（同名視窗才建得起來）再重建
                if recreating {
                    recreating = false;
                    let r = create_window(&app);
                    crate::perf::record("overlay_recreate", 0.0, r.is_ok(), serde_json::json!({ "error": r.err().map(|e| e.to_string()) }));
                }
                continue;
            };
            let in_game = matches!(phase.lock().unwrap().as_str(), "InProgress" | "Reconnect");
            let data = if in_game && enabled.any() {
                let start = Instant::now();
                let d = match http.get(URL).send().await {
                    Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
                    _ => None, // 載入畫面時 API 還沒開或回 404
                };
                stats.add(crate::perf::ms_since(start), d.is_some());
                d
            } else {
                None
            };
            match &data {
                Some(d) => rec.on_data(d),
                None => rec.on_gone(),
            }
            let hwnd = win.hwnd().map(|h| h.0 as isize).unwrap_or(0);
            let rect = data.as_ref().and_then(|_| game_rect(hwnd));
            match (&data, rect) {
                (Some(d), Some((x, y, w, h))) => {
                    let _ = win.set_position(PhysicalPosition::new(x, y));
                    let _ = win.set_size(PhysicalSize::new(w, h));
                    let scale = win.scale_factor().unwrap_or(1.0);
                    *GEOM.lock().unwrap() = Some(Geom { x, y, scale, hwnd });
                    *crate::ocr::RECT.lock().unwrap() = Some((x, y, w, h));
                    let kiwi = d["gameData"]["gameMode"].as_str().is_some_and(|m| m.starts_with("KIWI"));
                    // 海克斯資訊列關掉就不截圖辨識
                    crate::ocr::ACTIVE.store(kiwi && enabled.augment.load(Ordering::Relaxed), Ordering::Relaxed);
                    crate::ocr::on_level(d["activePlayer"]["level"].as_u64().unwrap_or(0), is_dead(d));
                    let _ = app.emit_to(LABEL, "live-game", d);
                    let now = crate::ocr::now_ms();
                    if !shown {
                        let _ = win.show(); // 穿透與否交給 spawn_hover
                        shown = true;
                        PONG.store(now as u64, Ordering::Relaxed); // 剛顯示：從現在開始算
                    }
                    if now - last_ping >= PING_EVERY_MS {
                        last_ping = now;
                        let _ = app.emit_to(LABEL, "overlay-ping", ());
                    }
                    let silent = now - PONG.load(Ordering::Relaxed) as f64;
                    if silent > DEAD_AFTER_MS {
                        crate::perf::record("overlay_dead", 0.0, false, serde_json::json!({ "silent_ms": silent.round() }));
                        let _ = win.destroy();
                        *GEOM.lock().unwrap() = None;
                        recreating = true;
                        shown = false;
                    }
                }
                _ => {
                    *GEOM.lock().unwrap() = None;
                    crate::ocr::ACTIVE.store(false, Ordering::Relaxed);
                    if data.is_none() {
                        crate::ocr::on_level(0, false); // 不在遊戲了（切到別的視窗不算，等級照記）
                    }
                    if shown {
                        let _ = win.hide();
                        let _ = app.emit_to(LABEL, "live-game", Value::Null);
                        shown = false;
                    }
                }
            }
        }
    });
}
