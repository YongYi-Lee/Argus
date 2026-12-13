//! 海克斯選卡辨識：遊戲 API 不給選卡資訊，只能看畫面。覆蓋層顯示中（遊戲在前景）時
//! 截遊戲畫面卡名那一條，用 PP-OCRv6 small 模型讀出卡名（ocr_onnx.rs），連同位置丟給覆蓋層。
//! 覆蓋視窗本身設成不被截圖（WDA_EXCLUDEFROMCAPTURE），不然會讀到自己畫的名稱。

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::AppHandle;

/// 截圖範圍（佔遊戲畫面的比例 x, y, 寬, 高）：只截卡名那一排。實測 4K 時卡名的上緣在畫面高度 40.1%、
/// 行高 1.9%，中心 x 在 21%–79%。上下各留 3% 給不同解析度的誤差。
const AREA: [f64; 4] = [0.15, 0.37, 0.70, 0.07];
/// 上次看起來是選卡畫面就密一點看（重骰會換卡），平常鬆一點，省 CPU。
const FAST: Duration = Duration::from_millis(500);
const SLOW: Duration = Duration::from_millis(1200);

/// 主迴圈在遊戲是大亂鬥：混亂、覆蓋層顯示中時設 true。
pub static ACTIVE: AtomicBool = AtomicBool::new(false);
/// 加速到什麼時候（now_ms）：點了重骰後新卡馬上要讀到，這段時間 BURST 一次。
static BURST_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const BURST: Duration = Duration::from_millis(100);
const BURST_MS: f64 = 2500.0;

/// 覆蓋層點了重骰：接下來 BURST_MS 內密集截圖。
#[tauri::command]
pub fn ocr_burst() {
    BURST_UNTIL.store((now_ms() + BURST_MS) as u64, Ordering::Relaxed);
}

fn bursting() -> bool {
    now_ms() < BURST_UNTIL.load(Ordering::Relaxed) as f64
}

/// 選卡等級（實測：開場 3 級、7 級、11 級、15 級）。重金屬地圖另外 18 級給一次「金屬」技能強化。
/// 21 級：等級上限平常是 18，有些場能升到 21，猜那時也給一次。沒給的話死掉時看 LOOK_MS 沒看到卡就歸零，多截幾秒而已。
const PICK_LEVELS: [u64; 5] = [3, 7, 11, 15, 21];
const HEAVY_METAL_LEVEL: u64 = 18;
/// 開場在泉水，升到 3 級當下就能選：先截這麼久。
const OPENING_MS: f64 = 60_000.0;
/// 開場第一次選完再截多久：重金屬地圖會緊接著出一排「金屬」卡。
const AFTER_FIRST_PICK_MS: f64 = 8_000.0;
/// 死掉時（有海克斯可選的話選卡畫面會自己跳出來）看多久；這段時間都沒看到卡就停。
const LOOK_MS: f64 = 5_000.0;
/// 看到卡之後延長多久（慢慢想、重骰）。
const SCAN_EXTEND_MS: f64 = 15_000.0;

/// 什麼時候截圖。目標是截最少次：海克斯只能在泉水選（開場、死掉、復活後還在泉水），
/// 所以線上升級時只記「待選次數」，等死掉才截。
///
/// - 開場：截到選完（最多 OPENING_MS），選完再看 AFTER_FIRST_PICK_MS，看到金屬卡就知道是重金屬地圖
/// - 升到選卡等級：待選 +1，看 LOOK_MS（人剛好在泉水的話卡會馬上出來）；重金屬地圖 18 級也算
/// - 死掉：有待選就截到選完（待選歸零），復活、走出泉水也照樣能選，所以不停；
///   沒待選的看 LOOK_MS，給不是升級給的海克斯（集滿四張卡多給一個）
/// - 死著 LOOK_MS 都沒看到卡：其實沒得選（點卡沒偵測到之類），待選歸零
#[derive(Default)]
struct Scan {
    level: u64,
    dead: bool,
    /// 還沒選的升級海克斯。
    pending: u64,
    heavy_metal: bool,
    /// 開場那次選完了沒（之後的選卡不用再多看）。
    opened: bool,
    /// 截到什麼時候（now_ms）。
    until: f64,
    /// 死掉後在找選卡畫面：直到 seen 之後 LOOK_MS 都沒看到卡為止。
    looking: bool,
    seen: f64,
}

impl Scan {
    /// 這次升級跨過幾個選卡等級。Argus 中途打開（last = 0）時前面的大概都選過了，最多算一個。
    fn crossed(&self, last: u64, now: u64) -> u64 {
        let metal = self.heavy_metal.then_some(HEAVY_METAL_LEVEL);
        let n = PICK_LEVELS.iter().copied().chain(metal).filter(|&l| last < l && l <= now).count() as u64;
        if last == 0 { n.min(1) } else { n }
    }

    fn update(&mut self, level: u64, dead: bool, now: f64) {
        if level == 0 {
            *self = Scan::default();
            return;
        }
        let n = self.crossed(self.level, level);
        self.level = level;
        if n > 0 {
            self.pending += n;
            // 開場在泉水，當下就能選。之後升級時也可能人在泉水（剛復活、回家），選卡畫面會馬上跳出來：
            // 看 LOOK_MS，看到卡就照常截到選完；在線上的話沒卡，等死掉再看。
            let look = if self.opened { LOOK_MS } else { OPENING_MS };
            self.until = self.until.max(now + look);
        }
        if dead && !self.dead {
            self.looking = true;
            self.seen = now;
        }
        self.dead = dead;
    }

    fn cards_seen(&mut self, now: f64) {
        self.until = self.until.max(now + SCAN_EXTEND_MS);
        self.seen = now;
    }

    fn picked(&mut self, metal: bool, now: f64) {
        self.pending = self.pending.saturating_sub(1);
        self.heavy_metal |= metal;
        if !self.opened {
            self.opened = true;
            self.until = now + AFTER_FIRST_PICK_MS;
        } else {
            self.until = 0.0;
        }
        if self.pending == 0 {
            self.looking = false;
        } else {
            self.seen = now; // 還有得選：下一排卡馬上會出來
        }
    }

    fn scanning(&mut self, now: f64) -> bool {
        // 有待選：截到選完為止，復活、走出泉水也照樣能選，所以活著時不停。
        // 死著卻一直沒看到卡 = 其實沒得選（點卡沒偵測到之類），待選歸零。沒待選的只看 LOOK_MS。
        if self.looking && now - self.seen > LOOK_MS && (self.dead || self.pending == 0) {
            self.looking = false;
            self.pending = 0;
        }
        now < self.until || self.looking
    }
}

static SCAN: std::sync::Mutex<Scan> = std::sync::Mutex::new(Scan {
    level: 0,
    dead: false,
    pending: 0,
    heavy_metal: false,
    opened: false,
    until: 0.0,
    looking: false,
    seen: 0.0,
});

/// 主迴圈每秒回報等級和是否死亡（不在遊戲時回報 0）。
pub fn on_level(level: u64, dead: bool) {
    let mut s = SCAN.lock().unwrap();
    let before = (s.level, s.dead);
    s.update(level, dead, now_ms());
    // 等級、死活變了才記（一場約 30 筆）：查「資訊列沒出來」時看那時有沒有在截圖、待選幾次
    if before != (s.level, s.dead) {
        let d = serde_json::json!({ "level": s.level, "dead": s.dead, "pending": s.pending, "metal": s.heavy_metal });
        drop(s);
        crate::perf::record("ocr_state", 0.0, true, d);
    }
}

fn scanning() -> bool {
    bursting() || SCAN.lock().unwrap().scanning(now_ms())
}

/// 覆蓋層：選好卡了。metal = 那排是重金屬地圖的金屬卡。
#[tauri::command]
pub fn ocr_picked(metal: bool) {
    SCAN.lock().unwrap().picked(metal, now_ms());
    BURST_UNTIL.store(0, Ordering::Relaxed);
}

/// 存「差一點」截圖的資料夾（data_dir/ocr_miss）：有卡位像卡名、整排卻沒過（可能漏讀），
/// 匯出辨識紀錄時一起打包。只留最近 MISS_KEEP 張，最多 MISS_EVERY_MS 存一張。
static MISS_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
const MISS_KEEP: usize = 30;
const MISS_EVERY_MS: f64 = 60_000.0;

/// BGRA（由上而下）存成 32 位元 BMP，小畫家、看圖軟體都打得開。
fn bmp(px: &[u8], w: u32, h: u32) -> Vec<u8> {
    let size = 54 + px.len() as u32;
    let mut b = Vec::with_capacity(size as usize);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&size.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&54u32.to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&(w as i32).to_le_bytes());
    b.extend_from_slice(&(-(h as i32)).to_le_bytes()); // 負的 = 由上而下
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&32u16.to_le_bytes());
    b.extend_from_slice(&[0u8; 24]); // BI_RGB、其餘填 0
    b.extend_from_slice(px);
    b
}

/// 存一張差一點的截圖，名稱帶上每個卡位最像的卡名和分數。
#[cfg_attr(not(windows), allow(dead_code))]
fn save_miss(label: &str, px: &[u8], w: u32, h: u32) {
    let Some(dir) = MISS_DIR.get() else { return };
    let _ = std::fs::create_dir_all(dir);
    let safe: String = label.chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).take(120).collect();
    let name = format!("{}_{safe}.bmp", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let ok = std::fs::write(dir.join(&name), bmp(px, w, h)).is_ok();
    crate::perf::record("augment_miss", 0.0, ok, serde_json::json!({ "file": name }));
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        files.sort(); // 檔名開頭是時間
        for f in &files[..files.len().saturating_sub(MISS_KEEP)] {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// 跟海克斯辨識有關的紀錄（perf.log 的 op），匯出時只挑這些。
const OCR_OPS: [&str; 4] = ["augment_", "ocr_", "phase", "app_start"];

/// 匯出檔名開頭（後面接時間）。
const EXPORT_PREFIX: &str = "Argus-辨識紀錄-";

/// 匯出辨識紀錄：perf.log 裡辨識相關的行、ocr_miss 截圖、版本和系統，打包成下載資料夾裡的 zip，
/// 讓使用者傳回來查辨識問題。回傳 zip 路徑。
#[tauri::command]
pub fn export_ocr_log(app: AppHandle) -> Result<String, String> {
    use std::io::Write;
    use tauri::Manager;
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let data = MISS_DIR.get().and_then(|d| d.parent()).ok_or("還沒初始化")?.to_path_buf();
    let out_dir = app.path().download_dir().map_err(|x| e(&x))?;
    // 每次匯出都包含最近全部的紀錄，舊的 zip 內容重複：先刪掉，下載資料夾只留最新一份
    if let Ok(rd) = std::fs::read_dir(&out_dir) {
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if name.starts_with(EXPORT_PREFIX) && name.ends_with(".zip") {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
    let path = out_dir.join(format!("{EXPORT_PREFIX}{}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).map_err(|x| e(&x))?);
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    // 舊的（perf.log.1）在前，時間才連續
    let mut log = String::new();
    for name in ["perf.log.1", "perf.log"] {
        let Ok(text) = std::fs::read_to_string(data.join(name)) else { continue };
        for line in text.lines() {
            let op = serde_json::from_str::<serde_json::Value>(line).ok().and_then(|v| v["op"].as_str().map(str::to_owned));
            if op.is_some_and(|op| OCR_OPS.iter().any(|p| op.starts_with(p))) {
                log.push_str(line);
                log.push('\n');
            }
        }
    }
    zip.start_file("ocr.log", opt).map_err(|x| e(&x))?;
    zip.write_all(log.as_bytes()).map_err(|x| e(&x))?;
    let info = serde_json::json!({
        "version": app.package_info().version.to_string(),
        "debug": cfg!(debug_assertions),
        "os": sysinfo::System::long_os_version(),
        "exported": chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        "game_rect": *RECT.lock().unwrap(),
    });
    zip.start_file("info.json", opt).map_err(|x| e(&x))?;
    zip.write_all(serde_json::to_string_pretty(&info).unwrap_or_default().as_bytes()).map_err(|x| e(&x))?;
    if let Ok(rd) = std::fs::read_dir(data.join("ocr_miss")) {
        for f in rd.flatten() {
            let Ok(bytes) = std::fs::read(f.path()) else { continue };
            zip.start_file(format!("ocr_miss/{}", f.file_name().to_string_lossy()), opt).map_err(|x| e(&x))?;
            zip.write_all(&bytes).map_err(|x| e(&x))?;
        }
    }
    zip.finish().map_err(|x| e(&x))?;
    let _ = tauri_plugin_opener::reveal_item_in_dir(&path);
    crate::perf::record("ocr_export", 0.0, true, serde_json::json!({ "bytes": std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) }));
    Ok(path.to_string_lossy().into_owned())
}

/// 遊戲畫面在螢幕上的位置（實體像素），主迴圈擺放覆蓋層時更新。
pub static RECT: std::sync::Mutex<Option<(i32, i32, u32, u32)>> = std::sync::Mutex::new(None);

/// 現在時間（毫秒）。截圖和點擊用同一個時鐘，覆蓋層用來丟掉點擊前截的舊結果。
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// 送給覆蓋層的一張卡：名稱、卡名中心 x、上緣 y、行高（佔遊戲畫面比例）。
#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    pub cx: f64,
    pub top: f64,
    pub h: f64,
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::*;

    /// 從螢幕截一塊（實體像素），回傳由上而下的 BGRA。
    pub fn capture(x: i32, y: i32, w: u32, h: u32) -> Option<Vec<u8>> {
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return None;
            }
            let mem = CreateCompatibleDC(Some(screen));
            let bmp = CreateCompatibleBitmap(screen, w as i32, h as i32);
            let old = SelectObject(mem, bmp.into());
            let ok = BitBlt(mem, 0, 0, w as i32, h as i32, Some(screen), x, y, SRCCOPY).is_ok();
            let mut info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32), // 負的 = 由上而下
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut px = vec![0u8; (w * h * 4) as usize];
            let rows = if ok { GetDIBits(mem, bmp, 0, h, Some(px.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) } else { 0 };
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, screen);
            (rows == h as i32).then_some(px)
        }
    }

    /// 覆蓋視窗不要被截到（Windows 10 2004 以後）。
    pub fn exclude_from_capture(hwnd: isize) {
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE};
        OVERLAY.store(hwnd, std::sync::atomic::Ordering::Relaxed);
        unsafe {
            let _ = SetWindowDisplayAffinity(HWND(hwnd as _), WDA_EXCLUDEFROMCAPTURE);
        }
    }

    static OVERLAY: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

    /// 截圖前再確認遊戲（或覆蓋層）在前景。主迴圈每秒才更新一次，切到別的視窗後那一秒內
    /// 不確認的話會截到別的程式的畫面。
    pub fn game_in_front() -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetForegroundWindow};
        use windows::core::{PCWSTR, w};
        unsafe {
            let fg = GetForegroundWindow();
            fg == HWND(OVERLAY.load(std::sync::atomic::Ordering::Relaxed) as _)
                || FindWindowW(w!("RiotWindowClass"), PCWSTR::null()).is_ok_and(|g| g == fg)
        }
    }

    /// 截卡名那一條（AREA）：(截圖, 寬, 高, 截圖在遊戲畫面裡的 x, y)。
    pub fn band(rect: (i32, i32, u32, u32)) -> Option<(Vec<u8>, u32, u32, f64, f64)> {
        let (gx, gy, gw, gh) = rect;
        let a = super::AREA;
        let (cx, cy) = (gx + (a[0] * gw as f64) as i32, gy + (a[1] * gh as f64) as i32);
        let (cw, ch) = ((a[2] * gw as f64) as u32, (a[3] * gh as f64) as u32);
        let px = capture(cx, cy, cw, ch)?;
        Some((px, cw, ch, (cx - gx) as f64, (cy - gy) as f64))
    }
}

#[cfg(windows)]
pub use win::exclude_from_capture;

#[cfg(not(windows))]
pub fn exclude_from_capture(_: isize) {}

/// 辨識模型：第一次要截圖時才載入（約 0.5 秒），之後一直留著。
#[cfg(windows)]
struct Reader {
    _env: ort::environment::Environment,
    model: crate::ocr_onnx::Model,
}

#[cfg(windows)]
impl Reader {
    /// 載入模型。卡名清單（static_data 下載的）還沒有時回 Ok(None)，晚點再試。
    fn load(models: &std::path::Path, data_dir: &std::path::Path) -> anyhow::Result<Option<Reader>> {
        let names = crate::ocr_onnx::augment_names(data_dir);
        if names.is_empty() {
            return Ok(None);
        }
        let env = crate::ocr_onnx::init(models)?;
        let model = crate::ocr_onnx::Model::load(&env, &models.join(crate::ocr_onnx::MODEL_FILE), &names)?;
        crate::perf::record("ocr_init", 0.0, true, serde_json::json!({ "names": names.len() }));
        Ok(Some(Reader { _env: env, model }))
    }
}

/// 背景執行緒：ACTIVE 時截圖辨識，把讀到的卡丟給覆蓋層（"augment-cards"）。
/// 沒讀到就送一次空陣列，讓覆蓋層收掉標示。
pub fn spawn(app: AppHandle, data_dir: std::path::PathBuf) {
    let _ = MISS_DIR.set(data_dir.join("ocr_miss"));
    #[cfg(windows)]
    std::thread::spawn(move || {
        use tauri::{Emitter, Manager};
        let models = match app.path().resource_dir() {
            Ok(d) => d.join("ocr"),
            Err(e) => {
                crate::perf::record("ocr_init", 0.0, false, serde_json::json!({ "error": e.to_string() }));
                return;
            }
        };
        let mut reader: Option<Reader> = None;
        let mut sent_empty = true;
        let mut was = false;
        let mut last_key = String::new();
        let mut last_miss = 0.0;
        let empty = |app: &AppHandle| {
            let _ = app.emit_to(crate::live::LABEL, "augment-cards", serde_json::json!({ "at": now_ms(), "cards": [] }));
        };
        loop {
            let rect = *RECT.lock().unwrap();
            let on = ACTIVE.load(Ordering::Relaxed) && rect.is_some() && scanning();
            if on != was {
                // 開始、停止截圖（切到別的視窗不算）
                was = on;
                crate::perf::record("ocr_scan", 0.0, true, serde_json::json!({ "on": on, "burst": bursting() }));
            }
            if on && reader.is_none() {
                match Reader::load(&models, &data_dir) {
                    Ok(r) => reader = r,
                    Err(e) => {
                        // 模型或 dll 壞了：記一次就不再試
                        crate::perf::record("ocr_init", 0.0, false, serde_json::json!({ "error": e.to_string() }));
                        return;
                    }
                }
            }
            let busy = match (rect, reader.as_mut()) {
                (Some(r), Some(rd)) if on && win::game_in_front() => {
                    let at = now_ms(); // 截圖時間
                    let (gw, gh) = (r.2 as f64, r.3 as f64);
                    let read = win::band(r).map(|(px, w, h, bx, by)| (rd.model.read(&px, w, h, bx, by, gw, gh), px, w, h));
                    let (cards, tried, ms) = match read {
                        Some((Ok(x), px, w, h)) => {
                            if x.cards.is_none() && x.tried.iter().any(|s| s.ok()) && at - last_miss > MISS_EVERY_MS {
                                // 有卡位像卡名、整排卻沒過：可能漏讀，存起來給匯出用
                                last_miss = at;
                                let label = x.tried.iter().map(|s| format!("{}{:.1}", s.name, s.per_char)).collect::<Vec<_>>().join("-");
                                save_miss(&label, &px, w, h);
                            }
                            (x.cards.unwrap_or_default(), x.tried, x.ms)
                        }
                        Some((Err(e), ..)) => {
                            crate::perf::record("ocr_error", 0.0, false, serde_json::json!({ "error": e.to_string() }));
                            (vec![], vec![], 0.0)
                        }
                        None => (vec![], vec![], 0.0),
                    };
                    // 讀到的卡變了才記（重骰、新的一輪、卡不見）；沒讀到時附上 3 張排法每格最像哪張，查漏讀
                    let key = cards.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("-");
                    if key != last_key {
                        last_key = key;
                        let d = if cards.is_empty() {
                            serde_json::json!({ "cards": [], "tried": tried.iter().map(|s| format!("{} {:.1}/{:.0}", s.name, s.per_char, s.margin)).collect::<Vec<_>>() })
                        } else {
                            serde_json::json!({
                                "cards": cards.iter().map(|s| &s.name).collect::<Vec<_>>(),
                                "score": cards.iter().map(|s| (s.per_char * 100.0).round() / 100.0).collect::<Vec<_>>(),
                                "margin": cards.iter().map(|s| s.margin.round()).collect::<Vec<_>>(),
                            })
                        };
                        crate::perf::record("augment_ocr", ms, true, d);
                    }
                    let any = !cards.is_empty();
                    if any {
                        let out: Vec<Card> = cards
                            .iter()
                            .map(|s| Card { name: s.name.clone(), cx: s.cx, top: crate::ocr_onnx::NAME_TOP, h: crate::ocr_onnx::NAME_H })
                            .collect();
                        let _ = app.emit_to(crate::live::LABEL, "augment-cards", serde_json::json!({ "at": at, "cards": out }));
                        SCAN.lock().unwrap().cards_seen(now_ms()); // 還在選（慢慢想、重骰）就繼續截
                    } else if !sent_empty {
                        empty(&app);
                    }
                    sent_empty = !any;
                    any // 選卡畫面才密集截圖
                }
                _ => {
                    if !sent_empty {
                        empty(&app);
                        sent_empty = true;
                    }
                    false
                }
            };
            std::thread::sleep(if bursting() { BURST } else if busy { FAST } else { SLOW });
        }
    });
    #[cfg(not(windows))]
    let _ = (app, data_dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bmp_header() {
        let b = bmp(&[1, 2, 3, 4, 5, 6, 7, 8], 2, 1);
        assert_eq!(&b[..2], b"BM");
        assert_eq!(b.len(), 62);
        assert_eq!(i32::from_le_bytes(b[18..22].try_into().unwrap()), 2);
        assert_eq!(i32::from_le_bytes(b[22..26].try_into().unwrap()), -1);
    }

    #[test]
    fn pick_levels() {
        let mut s = Scan::default();
        assert_eq!(s.crossed(0, 3), 1); // 開場
        assert_eq!(s.crossed(0, 9), 1); // Argus 中途打開：前面的大概選過了
        assert_eq!(s.crossed(6, 7), 1);
        assert_eq!(s.crossed(10, 12), 1); // 一次升兩級
        assert_eq!(s.crossed(6, 11), 2); // 跨過兩個選卡等級都沒死
        assert_eq!(s.crossed(7, 8), 0);
        assert_eq!(s.crossed(3, 3), 0);
        assert_eq!(s.crossed(17, 18), 0); // 一般地圖 18 級沒有
        s.heavy_metal = true;
        assert_eq!(s.crossed(17, 18), 1); // 重金屬地圖的技能強化
        assert_eq!(s.crossed(19, 21), 1); // 能升到 21 的場
        assert_eq!(s.crossed(15, 21), 2); // 18、21（重金屬）
    }

    /// 一場的時間軸：秒 → 毫秒。
    const S: f64 = 1000.0;

    #[test]
    fn scans_opening_then_stops() {
        let mut s = Scan::default();
        s.update(1, false, 0.0);
        assert!(!s.scanning(1.0 * S));
        s.update(3, false, 2.0 * S); // 開場升到 3 級，人在泉水
        assert!(s.scanning(3.0 * S));
        s.picked(false, 10.0 * S);
        assert!(s.scanning(15.0 * S)); // 選完多看一下有沒有金屬卡
        assert!(!s.scanning(19.0 * S));
        assert!(!s.heavy_metal);
    }

    #[test]
    fn heavy_metal_second_pick_and_level_18() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 10.0 * S);
        s.cards_seen(12.0 * S); // 金屬卡出現
        s.picked(true, 14.0 * S);
        assert!(s.heavy_metal);
        assert!(!s.scanning(15.0 * S)); // 之後的選卡選完馬上停
        s.update(17, false, 90.0 * S);
        s.pending = 0;
        s.update(18, false, 100.0 * S);
        assert_eq!(s.pending, 1);
    }

    #[test]
    fn level_up_waits_for_death() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 5.0 * S);
        s.update(7, false, 300.0 * S); // 在線上升級：看一下就停
        assert!(s.scanning(301.0 * S));
        assert!(!s.scanning(306.0 * S));
        assert_eq!(s.pending, 1);
        s.update(7, true, 400.0 * S); // 死了
        assert!(s.scanning(401.0 * S));
        s.cards_seen(402.0 * S);
        s.picked(false, 410.0 * S);
        assert!(!s.scanning(411.0 * S));
    }

    #[test]
    fn keeps_scanning_after_respawn_while_cards_show() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 5.0 * S);
        s.update(7, false, 300.0 * S);
        s.update(7, true, 400.0 * S);
        s.cards_seen(401.0 * S);
        s.update(7, false, 420.0 * S); // 沒選就復活：走出泉水也能選，截到選完
        assert!(s.scanning(450.0 * S));
        assert!(s.scanning(600.0 * S));
        s.picked(false, 610.0 * S);
        assert!(!s.scanning(611.0 * S));
    }

    #[test]
    fn resyncs_on_next_death_if_pick_was_missed() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 5.0 * S);
        s.update(7, false, 300.0 * S);
        s.update(7, true, 400.0 * S);
        s.cards_seen(401.0 * S);
        s.update(7, false, 420.0 * S); // 復活後選了，但點卡沒偵測到：一直截
        assert!(s.scanning(500.0 * S));
        s.update(7, true, 600.0 * S); // 下次死掉沒看到卡：歸零
        assert!(!s.scanning(606.0 * S));
        assert_eq!(s.pending, 0);
    }

    #[test]
    fn level_up_in_fountain_after_respawn() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 5.0 * S);
        s.update(10, true, 400.0 * S); // 死了，沒有待選
        assert!(!s.scanning(406.0 * S));
        s.update(10, false, 420.0 * S); // 復活，還在泉水
        s.update(11, false, 425.0 * S); // 剛好升到 11 級：選卡畫面馬上跳出來
        assert!(s.scanning(426.0 * S));
        s.cards_seen(427.0 * S);
        assert!(s.scanning(440.0 * S)); // 慢慢想也繼續截
        s.picked(false, 441.0 * S);
        assert!(!s.scanning(442.0 * S));
        assert_eq!(s.pending, 0);
    }

    #[test]
    fn death_without_pending_looks_briefly() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 5.0 * S);
        s.update(5, true, 200.0 * S); // 死了，沒有待選
        assert!(s.scanning(203.0 * S)); // 看一下有沒有多給的（集滿四張卡）
        assert!(!s.scanning(206.0 * S));
        assert!(!s.scanning(220.0 * S));
    }

    #[test]
    fn dead_without_cards_clears_pending() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 5.0 * S);
        s.update(7, false, 300.0 * S);
        s.update(7, true, 400.0 * S); // 死了但選卡畫面沒出來：其實選過了（點卡沒偵測到）
        assert!(!s.scanning(406.0 * S));
        assert_eq!(s.pending, 0);
    }

    #[test]
    fn two_pending_picks_in_one_death() {
        let mut s = Scan::default();
        s.update(3, false, 0.0);
        s.picked(false, 5.0 * S);
        s.update(11, false, 500.0 * S); // 7、11 都在線上升的
        assert_eq!(s.pending, 2);
        s.update(11, true, 600.0 * S);
        s.cards_seen(601.0 * S);
        s.picked(false, 605.0 * S);
        assert!(s.scanning(608.0 * S)); // 第二排馬上出來
        s.cards_seen(608.0 * S);
        s.picked(false, 612.0 * S);
        assert!(!s.scanning(613.0 * S));
    }

}
