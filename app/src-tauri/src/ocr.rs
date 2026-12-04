//! 海克斯選卡辨識：遊戲 API 不給選卡資訊，只能看畫面。覆蓋層顯示中（遊戲在前景）時
//! 截遊戲畫面中間那一塊，用 Windows 內建 OCR（繁中）讀出文字和位置，丟給覆蓋層比對海克斯名稱。
//! 覆蓋視窗本身設成不被截圖（WDA_EXCLUDEFROMCAPTURE），不然會讀到自己畫的名稱。

use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// 一行文字，位置是佔遊戲畫面寬高的比例（0–1）。
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 截圖範圍（佔遊戲畫面的比例 x, y, 寬, 高）：只截卡名那一排。實測 4K 時卡名的上緣在畫面高度 40.1%、
/// 行高 1.9%（316 / 319 次都一樣），中心 x 在 21%–79%。上下各留 3% 給不同解析度的誤差。
/// 以前截 30%–50%，會讀進商店的裝備名（30%）和卡片說明（46%–49%），商店畫面被當成選卡一直截圖。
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
/// 最近一次截的圖（原始解析度、由上而下的 BGRA）和截圖時間。
struct Frame {
    px: Vec<u8>,
    w: u32,
    h: u32,
}
static LAST: std::sync::Mutex<Option<Frame>> = std::sync::Mutex::new(None);
/// 存辨識失敗截圖的資料夾（data_dir/ocr_miss），只留最近 MISS_KEEP 張。
static MISS_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
const MISS_KEEP: usize = 30;
/// 這次開著期間存過的文字：同一種讀錯只存一張。
static MISS_SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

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

pub(crate) fn bmp_bytes(px: &[u8], w: u32, h: u32) -> Vec<u8> {
    bmp(px, w, h)
}

/// 影子辨識（ocr_onnx）用：大亂鬥中、遊戲在前景時截卡名那一條（AREA）。
#[cfg(windows)]
pub(crate) struct Band {
    /// BGRA，由上而下。
    pub px: Vec<u8>,
    pub w: u32,
    pub h: u32,
    /// 截圖在遊戲畫面裡的位置（像素）。
    pub x: f64,
    pub y: f64,
    /// 遊戲畫面大小（像素）。
    pub gw: f64,
    pub gh: f64,
}

#[cfg(windows)]
pub(crate) fn capture_for_onnx() -> Option<Band> {
    let (gx, gy, gw, gh) = (*RECT.lock().unwrap())?;
    if !ACTIVE.load(Ordering::Relaxed) || !win::game_in_front() {
        return None;
    }
    let a = AREA;
    let (cx, cy) = (gx + (a[0] * gw as f64) as i32, gy + (a[1] * gh as f64) as i32);
    let (cw, ch) = ((a[2] * gw as f64) as u32, (a[3] * gh as f64) as u32);
    let px = win::capture(cx, cy, cw, ch)?;
    Some(Band { px, w: cw, h: ch, x: (cx - gx) as f64, y: (cy - gy) as f64, gw: gw as f64, gh: gh as f64 })
}

/// 覆蓋層：同一排有卡名對上，但這幾行像卡名卻沒對上（讀錯字）。把最近一張截圖存下來，之後拿來加對照表。
#[tauri::command]
pub fn ocr_miss(texts: Vec<String>) {
    let texts: Vec<String> = texts.into_iter().take(4).map(|t| t.chars().take(20).collect()).collect();
    {
        let mut seen = MISS_SEEN.lock().unwrap();
        if texts.iter().all(|t| seen.contains(t)) {
            return;
        }
        seen.extend(texts.iter().cloned());
    }
    let Some(dir) = MISS_DIR.get() else { return };
    let Some(frame) = LAST.lock().unwrap().as_ref().map(|f| bmp(&f.px, f.w, f.h)) else { return };
    let _ = std::fs::create_dir_all(dir);
    let safe: String = texts.join("_").chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).collect();
    let name = format!("{}_{safe}.bmp", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let ok = std::fs::write(dir.join(&name), frame).is_ok();
    crate::perf::record("augment_miss", 0.0, ok, serde_json::json!({ "texts": texts, "file": name }));
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        files.sort(); // 檔名開頭是時間
        for f in &files[..files.len().saturating_sub(MISS_KEEP)] {
            let _ = std::fs::remove_file(f);
        }
    }
}

/// 跟海克斯辨識有關的紀錄（perf.log 的 op），匯出時只挑這些。
const OCR_OPS: [&str; 5] = ["augment_", "ocr_", "onnx_", "phase", "app_start"];

/// 匯出辨識紀錄：perf.log 裡辨識相關的行、ocr_miss 截圖、版本和系統，打包成下載資料夾裡的 zip，
/// 讓使用者傳回來查辨識問題。回傳 zip 路徑。
#[tauri::command]
pub fn export_ocr_log(app: AppHandle) -> Result<String, String> {
    use std::io::Write;
    use tauri::Manager;
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let data = MISS_DIR.get().and_then(|d| d.parent()).ok_or("還沒初始化")?.to_path_buf();
    let out_dir = app.path().download_dir().map_err(|x| e(&x))?;
    let path = out_dir.join(format!("Argus-辨識紀錄-{}.zip", chrono::Local::now().format("%Y%m%d-%H%M%S")));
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

/// 像不像選卡畫面：至少兩行中文在同一高度（差不到 2%）、左右隔 8% 以上（一排卡名）。
/// 平常畫面也常讀到中文（英雄頭上的玩家名稱），只看有沒有中文的話整場都會密集截圖。
fn looks_like_cards(lines: &[Line]) -> bool {
    lines.iter().enumerate().any(|(i, a)| {
        lines[i + 1..].iter().any(|b| (a.y - b.y).abs() < 0.02 && ((a.x + a.w / 2.0) - (b.x + b.w / 2.0)).abs() >= 0.08)
    })
}

fn cjk_len(s: &str) -> usize {
    s.chars().filter(|c| ('\u{4e00}'..='\u{9fff}').contains(c)).count()
}

/// 截圖用哪幾種縮小倍數辨識。4K 原尺寸和縮一半各讀一次再合併：兩種各有讀不到的卡名
/// （縮一半時「力量金屬」會拆成「力」「屬」；原尺寸偶爾漏掉別張）。截圖範圍只有一條窄帶，讀兩次也很快。
pub fn scales(h: u32) -> &'static [u32] {
    if h > 1500 { &[1, 2] } else { &[1] }
}

/// 合併兩次辨識的結果：兩邊讀到的都留著，交給覆蓋層比對卡名時挑對得上的（同一張卡兩邊常常一邊讀對、
/// 一邊讀成亂碼，在這裡猜哪個對會猜錯）。只去掉同一個位置（中心 x 差不到 4% 畫面寬、上緣差不到 1.2% 畫面高）一模一樣的字。
pub fn merge_lines(out: &mut Vec<Line>, more: Vec<Line>) {
    let center = |l: &Line| l.x + l.w / 2.0;
    let key = |l: &Line| l.text.split_whitespace().collect::<String>();
    for l in more {
        if !out.iter().any(|o| (center(o) - center(&l)).abs() < 0.04 && (o.y - l.y).abs() < 0.012 && key(o) == key(&l)) {
            out.push(l);
        }
    }
}

/// BGRA 影像縮小 f 倍（f×f 取平均）。
pub fn downscale(px: &[u8], w: u32, h: u32, f: u32) -> (Vec<u8>, u32, u32) {
    if f <= 1 {
        return (px.to_vec(), w, h);
    }
    let (nw, nh) = (w / f, h / f);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    let n = f * f;
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0u32; 4];
            for dy in 0..f {
                let row = ((y * f + dy) * w + x * f) as usize * 4;
                for dx in 0..f as usize {
                    for c in 0..4 {
                        acc[c] += px[row + dx * 4 + c] as u32;
                    }
                }
            }
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n) as u8;
            }
        }
    }
    (out, nw, nh)
}

#[cfg(windows)]
mod win {
    use super::Line;
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Security::Cryptography::CryptographicBuffer;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Gdi::*;
    use windows::core::HSTRING;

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

    pub fn engine() -> Option<OcrEngine> {
        let lang = Language::CreateLanguage(&HSTRING::from("zh-Hant-TW")).ok()?;
        OcrEngine::TryCreateFromLanguage(&lang).ok().or_else(|| OcrEngine::TryCreateFromUserProfileLanguages().ok())
    }

    /// 讀出每一行文字和外框（像素）。
    pub fn recognize(engine: &OcrEngine, px: &[u8], w: u32, h: u32) -> windows::core::Result<Vec<(String, [f32; 4])>> {
        let buf = CryptographicBuffer::CreateFromByteArray(px)?;
        let bmp = SoftwareBitmap::CreateCopyFromBuffer(&buf, BitmapPixelFormat::Bgra8, w as i32, h as i32)?;
        let res = engine.RecognizeAsync(&bmp)?.join()?;
        let mut out = Vec::new();
        for line in res.Lines()? {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                x0 = x0.min(r.X);
                y0 = y0.min(r.Y);
                x1 = x1.max(r.X + r.Width);
                y1 = y1.max(r.Y + r.Height);
            }
            if x1 > x0 {
                out.push((line.Text()?.to_string(), [x0, y0, x1 - x0, y1 - y0]));
            }
        }
        Ok(out)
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

    pub fn lines(engine: &OcrEngine, rect: (i32, i32, u32, u32)) -> Option<Vec<Line>> {
        let (gx, gy, gw, gh) = rect;
        let a = super::AREA;
        let (cx, cy) = (gx + (a[0] * gw as f64) as i32, gy + (a[1] * gh as f64) as i32);
        let (cw, ch) = ((a[2] * gw as f64) as u32, (a[3] * gh as f64) as u32);
        let raw = capture(cx, cy, cw, ch)?;
        let mut out: Vec<Line> = Vec::new();
        for &f in super::scales(gh) {
            let (px, w, h) = super::downscale(&raw, cw, ch, f);
            let s = f as f64;
            let found = recognize(engine, &px, w, h).ok()?;
            let more: Vec<Line> = found
                .into_iter()
                .map(|(text, r)| Line {
                    text,
                    x: (cx - gx) as f64 / gw as f64 + r[0] as f64 * s / gw as f64,
                    y: (cy - gy) as f64 / gh as f64 + r[1] as f64 * s / gh as f64,
                    w: r[2] as f64 * s / gw as f64,
                    h: r[3] as f64 * s / gh as f64,
                })
                .collect();
            super::merge_lines(&mut out, more);
        }
        *super::LAST.lock().unwrap() = Some(super::Frame { px: raw, w: cw, h: ch }); // 卡名沒對上時存檔用（原始解析度）
        Some(out)
    }
}

#[cfg(windows)]
pub use win::exclude_from_capture;

#[cfg(not(windows))]
pub fn exclude_from_capture(_: isize) {}

/// 背景執行緒：ACTIVE 時截圖辨識，把讀到的中文行丟給覆蓋層（"augment-ocr"）。
/// 沒讀到東西就送一次空陣列，讓覆蓋層收掉標示。
pub fn spawn(app: AppHandle, data_dir: std::path::PathBuf) {
    let _ = MISS_DIR.set(data_dir.join("ocr_miss"));
    // 試驗中的 ONNX 辨識：只在開發版、資料夾裡有模型時跑，結果只記錄不顯示
    #[cfg(all(windows, debug_assertions))]
    crate::ocr_onnx::spawn(data_dir.clone());
    #[cfg(windows)]
    std::thread::spawn(move || {
        let Some(engine) = win::engine() else {
            crate::perf::record("augment_ocr", 0.0, false, serde_json::json!({ "error": "沒有可用的 OCR 語言" }));
            return;
        };
        let mut sent_empty = true;
        let mut last_log = Instant::now() - Duration::from_secs(60);
        let mut was = false;
        loop {
            let rect = *RECT.lock().unwrap();
            let on = ACTIVE.load(Ordering::Relaxed) && rect.is_some() && scanning();
            if on != was {
                // 開始、停止截圖（切到別的視窗不算）
                was = on;
                crate::perf::record("ocr_scan", 0.0, true, serde_json::json!({ "on": on, "burst": bursting() }));
            }
            let busy = match (ACTIVE.load(Ordering::Relaxed), rect) {
                (true, Some(r)) if on && win::game_in_front() => {
                    let start = Instant::now();
                    let at = now_ms(); // 截圖時間
                    let lines: Vec<Line> = win::lines(&engine, r)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|l| cjk_len(&l.text) >= 2)
                        .collect();
                    let ms = crate::perf::ms_since(start);
                    if !lines.is_empty() && last_log.elapsed() >= Duration::from_secs(3) {
                        last_log = Instant::now();
                        // 文字加位置（佔畫面比例 x,y,高），之後拿來校準資訊列的位置
                        let texts: Vec<String> = lines
                            .iter()
                            .take(12)
                            .map(|l| format!("{} @{:.3},{:.3},{:.3}", l.text, l.x + l.w / 2.0, l.y, l.h))
                            .collect();
                        crate::perf::record("augment_ocr", ms, true, serde_json::json!({ "lines": texts }));
                    }
                    let any = !lines.is_empty();
                    if any || !sent_empty {
                        let _ = app.emit_to(crate::live::LABEL, "augment-ocr", serde_json::json!({ "at": at, "lines": &lines }));
                        sent_empty = !any;
                    }
                    let cards = looks_like_cards(&lines); // 像選卡畫面才密集截圖
                    if cards {
                        SCAN.lock().unwrap().cards_seen(now_ms()); // 還在選（慢慢想、重骰）就繼續截
                    }
                    cards
                }
                _ => {
                    if !sent_empty {
                        let _ = app.emit_to(crate::live::LABEL, "augment-ocr", serde_json::json!({ "at": now_ms(), "lines": [] }));
                        sent_empty = true;
                    }
                    false
                }
            };
            std::thread::sleep(if bursting() { BURST } else if busy { FAST } else { SLOW });
        }
    });
    #[cfg(not(windows))]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downscale_averages_blocks() {
        // 2×2 影像縮成 1×1：四個像素平均
        let px = [0, 0, 0, 255, 100, 100, 100, 255, 200, 200, 200, 255, 100, 100, 100, 255];
        let (out, w, h) = downscale(&px, 2, 2, 2);
        assert_eq!((w, h), (1, 1));
        assert_eq!(out, vec![100, 100, 100, 255]);
        assert_eq!(downscale(&px, 2, 2, 1).0, px.to_vec());
        assert_eq!(scales(2160), &[1, 2]);
        assert_eq!(scales(1080), &[1]);
    }

    /// 手動驗證 OCR 讀得到卡名：OCR_RAW=1920x1080 的 BGRA 原始檔，cargo test ocr_raw -- --ignored --nocapture
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn ocr_raw() {
        let px = std::fs::read(std::env::var("OCR_RAW").unwrap()).unwrap();
        let engine = win::engine().expect("OCR 語言");
        for l in win::recognize(&engine, &px, 1920, 1080).unwrap() {
            println!("{:?}", l);
        }
    }

    /// 拿存下來的辨識失敗截圖（ocr_miss/*.bmp）試不同縮放：OCR_BMP=檔案 cargo test ocr_bmp -- --ignored --nocapture
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn ocr_bmp() {
        let b = std::fs::read(std::env::var("OCR_BMP").unwrap()).unwrap();
        let w = i32::from_le_bytes(b[18..22].try_into().unwrap()) as u32;
        let h = i32::from_le_bytes(b[22..26].try_into().unwrap()).unsigned_abs();
        let px = &b[54..];
        let engine = win::engine().expect("OCR 語言");
        let mut merged = Vec::new();
        for f in [1, 2] {
            let (p, pw, ph) = downscale(px, w, h, f);
            let s = f as f64;
            let more = win::recognize(&engine, &p, pw, ph).unwrap().into_iter();
            let more = more.map(|(text, r)| Line { text, x: r[0] as f64 * s / w as f64, y: r[1] as f64 * s / h as f64 * 0.07, w: r[2] as f64 * s / w as f64, h: 0.0 });
            merge_lines(&mut merged, more.collect());
            let t = Instant::now();
            let _ = win::recognize(&engine, &p, pw, ph).unwrap();
            println!("縮 {f} 倍（{pw}x{ph}，{} ms）", t.elapsed().as_millis());
            for (t, _) in win::recognize(&engine, &p, pw, ph).unwrap() {
                println!("  {t}");
            }
        }
        println!("合併：{:?}", merged.iter().map(|l| l.text.as_str()).collect::<Vec<_>>());
        let j: Vec<_> = merged.iter().map(|l| serde_json::json!({ "text": l.text, "x": l.x, "y": l.y, "w": l.w, "h": 0.019 })).collect();
        println!("JSON {}", serde_json::Value::from(j));
    }

    #[test]
    fn merge_keeps_lines_only_one_scale_read() {
        let l = |t: &str, x: f64| Line { text: t.into(), x, y: 0.40, w: 0.05, h: 0.019 };
        let mut out = vec![l("鞭擊金屬", 0.475), l("幺攵开刂省g", 0.667)];
        merge_lines(&mut out, vec![l("力量金屬", 0.283), l("鞭 擊 金 屬", 0.476), l("最糹冬型態", 0.667)]);
        let t: Vec<_> = out.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(t, ["鞭擊金屬", "幺攵开刂省g", "力量金屬", "最糹冬型態"]);
    }

    #[test]
    fn bmp_header() {
        let b = bmp(&[1, 2, 3, 4, 5, 6, 7, 8], 2, 1);
        assert_eq!(&b[..2], b"BM");
        assert_eq!(b.len(), 62);
        assert_eq!(i32::from_le_bytes(b[18..22].try_into().unwrap()), 2);
        assert_eq!(i32::from_le_bytes(b[22..26].try_into().unwrap()), -1);
    }

    /// 手動驗證截圖加 OCR 串得起來：cargo test ocr_screen -- --ignored --nocapture
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn ocr_screen() {
        let engine = win::engine().expect("OCR 語言");
        let start = Instant::now();
        let lines = win::lines(&engine, (0, 0, 3840, 2160)).expect("截圖或辨識失敗");
        println!("{} 行，{:.0} ms", lines.len(), start.elapsed().as_millis());
        for l in lines.iter().take(20) {
            println!("{:?}", l);
        }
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

    #[test]
    fn detects_card_row() {
        let l = |x: f64, y: f64| Line { text: "名稱".into(), x, y, w: 0.04, h: 0.019 };
        assert!(looks_like_cards(&[l(0.29, 0.40), l(0.48, 0.40), l(0.67, 0.40)]));
        assert!(!looks_like_cards(&[l(0.40, 0.40)])); // 只有一個玩家名稱
        assert!(!looks_like_cards(&[l(0.40, 0.40), l(0.42, 0.40)])); // 擠在一起
        assert!(!looks_like_cards(&[l(0.30, 0.32), l(0.60, 0.45)])); // 不同高度
    }

    #[test]
    fn counts_cjk() {
        assert_eq!(cjk_len("吸血鬼 123"), 3);
        assert_eq!(cjk_len("abc"), 0);
    }
}
