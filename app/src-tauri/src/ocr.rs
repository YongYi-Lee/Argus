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

/// 截圖範圍（佔遊戲畫面的比例 x, y, 寬, 高）：只截卡名那一排。實測 4K 時卡名的上緣在畫面高度 40%、
/// 行高 1.9%（91 次都一樣），上下各留 10% 給不同解析度的誤差。範圍小 OCR 快，也不會讀進擊殺訊息、聊天、商店。
const AREA: [f64; 4] = [0.08, 0.30, 0.84, 0.20];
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

/// 什麼時候截圖：有海克斯還沒選時，畫面下方中間會有一顆藍色按鈕（卡片關掉也在、走出泉水也在，
/// 選完才消失；連續兩次可選時會一直亮著）。什麼時候真的跑 OCR 見 `Scan`。
/// 找按鈕的範圍（佔遊戲畫面的比例 x, y, 寬, 高）：畫面中間偏下。HUD 縮放會改變大小和位置，所以範圍抓寬一點。
const BUTTON_AREA: [f64; 4] = [0.30, 0.75, 0.40, 0.25];
/// 按鈕內的藍色：R 低、G 和 B 高。實測填色從 (24,116,139) 漸層到 (38,221,243)。
fn is_button_blue(b: u8, g: u8, r: u8) -> bool {
    r < 90 && g >= 100 && b >= 125 && g as u16 >= r as u16 * 2 && b as u16 + 40 >= g as u16
}
/// 按鈕填色（實測）：寬約畫面高度的 21%、高約 5.6%。HUD 縮小時會更小，門檻取一半以下。
/// 一般畫面的藍色（技能特效、水）很少是這麼寬、這麼多列的實心色塊；誤判也只是多跑幾次 OCR。
const BUTTON_MIN_RUN: f64 = 0.08;
const BUTTON_MIN_ROWS: f64 = 0.02;

/// BGRA 影像（w×h）裡有沒有那顆藍按鈕：連續 min_rows 列以上，每列都有一段至少 min_run 寬的藍色。
/// gh = 遊戲畫面高度（門檻用它算，跟截圖範圍無關）。
fn has_button(px: &[u8], w: u32, h: u32, gh: u32) -> bool {
    let min_run = (BUTTON_MIN_RUN * gh as f64) as u32;
    let min_rows = ((BUTTON_MIN_ROWS * gh as f64) as u32).max(2);
    let mut rows = 0;
    for y in 0..h {
        let row = &px[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
        let (mut run, mut best) = (0, 0);
        for p in row.chunks_exact(4) {
            if is_button_blue(p[0], p[1], p[2]) {
                run += 1;
                best = best.max(run);
            } else {
                run = 0;
            }
        }
        rows = if best >= min_run { rows + 1 } else { 0 };
        if rows >= min_rows {
            return true;
        }
    }
    false
}

/// 按鈕偶爾被特效擋住一下，這段時間內都算還在。
const BUTTON_GRACE_MS: f64 = 3000.0;
/// 開場在泉水，第一次看到按鈕先截這麼久。
const OPENING_MS: f64 = 60_000.0;
/// 復活後還在泉水附近、也還能選：按鈕還亮著就再截這麼久。
const RESPAWN_MS: f64 = 10_000.0;
/// 選完一排再看多久：重金屬地圖開場、18 級會緊接著出一排「金屬」卡（按鈕會一直亮著）。
const AFTER_PICK_MS: f64 = 8_000.0;
/// 看到卡之後延長多久（慢慢想、重骰）。
const SCAN_EXTEND_MS: f64 = 15_000.0;

/// 什麼時候跑 OCR。按鈕便宜（截一小塊數像素），每輪都看；OCR 貴，只在「有得選」而且「卡可能開著」時跑：
/// - 有得選 = 按鈕亮著。不是升級給的海克斯（集滿四張卡多給一個）、點卡沒偵測到，都看按鈕就知道，不用推算
/// - 卡可能開著 = 死掉（選卡畫面會自己跳出來）、開場、剛復活、剛看到卡或剛選完一排
/// - 在線上按鈕亮著不截：等死掉或回泉水
#[derive(Default)]
struct Scan {
    dead: bool,
    /// 這場已經開始過開場那段了沒（Argus 中途打開的話，第一次看到按鈕也當開場）。
    opened: bool,
    /// 死亡以外，截到什麼時候（now_ms）。
    until: f64,
    /// 上次看到按鈕（now_ms）。
    button_at: Option<f64>,
}

impl Scan {
    fn button_visible(&self, now: f64) -> bool {
        self.button_at.is_some_and(|t| now - t < BUTTON_GRACE_MS)
    }

    /// 主迴圈每秒回報：在不在遊戲、自己死了沒。
    fn update(&mut self, in_game: bool, dead: bool, now: f64) {
        if !in_game {
            *self = Scan::default();
            return;
        }
        if self.dead && !dead {
            self.until = self.until.max(now + RESPAWN_MS);
        }
        self.dead = dead;
    }

    fn button(&mut self, seen: bool, now: f64) {
        if !seen {
            return;
        }
        self.button_at = Some(now);
        if !self.opened {
            self.opened = true;
            self.until = self.until.max(now + OPENING_MS);
        }
    }

    fn cards_seen(&mut self, now: f64) {
        self.until = self.until.max(now + SCAN_EXTEND_MS);
    }

    fn picked(&mut self, now: f64) {
        self.until = now + AFTER_PICK_MS;
    }

    fn scanning(&self, now: f64) -> bool {
        self.button_visible(now) && (self.dead || now < self.until)
    }
}

static SCAN: std::sync::Mutex<Scan> = std::sync::Mutex::new(Scan { dead: false, opened: false, until: 0.0, button_at: None });

/// 主迴圈每秒回報（不在遊戲時 in_game = false）。
pub fn on_game(in_game: bool, dead: bool) {
    SCAN.lock().unwrap().update(in_game, dead, now_ms());
}

fn scanning() -> bool {
    bursting() || SCAN.lock().unwrap().scanning(now_ms())
}

/// 覆蓋層：選好卡了。按鈕還亮著（還有一排）就再看 AFTER_PICK_MS。
#[tauri::command]
pub fn ocr_picked() {
    SCAN.lock().unwrap().picked(now_ms());
    BURST_UNTIL.store(0, Ordering::Relaxed);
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

/// 截圖要縮多少：OCR 字太大太小都不準，也越大越慢。4K 縮一半，1080p 不縮。
pub fn shrink(h: u32) -> u32 {
    if h > 1500 { 2 } else { 1 }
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

    /// 截畫面下方中間那一塊，看有沒有「還沒選海克斯」的藍按鈕。
    pub fn button(rect: (i32, i32, u32, u32)) -> Option<bool> {
        let (gx, gy, gw, gh) = rect;
        let a = super::BUTTON_AREA;
        let (cx, cy) = (gx + (a[0] * gw as f64) as i32, gy + (a[1] * gh as f64) as i32);
        let (cw, ch) = ((a[2] * gw as f64) as u32, (a[3] * gh as f64) as u32);
        let px = capture(cx, cy, cw, ch)?;
        Some(super::has_button(&px, cw, ch, gh))
    }

    pub fn lines(engine: &OcrEngine, rect: (i32, i32, u32, u32)) -> Option<Vec<Line>> {
        let (gx, gy, gw, gh) = rect;
        let a = super::AREA;
        let (cx, cy) = (gx + (a[0] * gw as f64) as i32, gy + (a[1] * gh as f64) as i32);
        let (cw, ch) = ((a[2] * gw as f64) as u32, (a[3] * gh as f64) as u32);
        let px = capture(cx, cy, cw, ch)?;
        let f = super::shrink(gh);
        let (px, w, h) = super::downscale(&px, cw, ch, f);
        let found = recognize(engine, &px, w, h).ok()?;
        let s = f as f64;
        Some(
            found
                .into_iter()
                .map(|(text, r)| Line {
                    text,
                    x: (cx - gx) as f64 / gw as f64 + r[0] as f64 * s / gw as f64,
                    y: (cy - gy) as f64 / gh as f64 + r[1] as f64 * s / gh as f64,
                    w: r[2] as f64 * s / gw as f64,
                    h: r[3] as f64 * s / gh as f64,
                })
                .collect(),
        )
    }
}

#[cfg(windows)]
pub use win::exclude_from_capture;

#[cfg(not(windows))]
pub fn exclude_from_capture(_: isize) {}

/// 背景執行緒：ACTIVE 時截圖辨識，把讀到的中文行丟給覆蓋層（"augment-ocr"）。
/// 沒讀到東西就送一次空陣列，讓覆蓋層收掉標示。
pub fn spawn(app: AppHandle) {
    #[cfg(windows)]
    std::thread::spawn(move || {
        let Some(engine) = win::engine() else {
            crate::perf::record("augment_ocr", 0.0, false, serde_json::json!({ "error": "沒有可用的 OCR 語言" }));
            return;
        };
        let mut sent_empty = true;
        let mut last_log = Instant::now() - Duration::from_secs(60);
        let mut button_was = false;
        loop {
            let rect = *RECT.lock().unwrap();
            let active = ACTIVE.load(Ordering::Relaxed);
            if let (true, Some(r)) = (active, rect)
                && win::game_in_front()
            {
                let start = Instant::now();
                let seen = win::button(r).unwrap_or(false);
                SCAN.lock().unwrap().button(seen, now_ms());
                if seen != button_was {
                    button_was = seen;
                    // 按鈕出現/消失記一筆，對照實際有沒有選卡，確認偵測準不準
                    crate::perf::record("augment_button", crate::perf::ms_since(start), true, serde_json::json!({ "visible": seen }));
                }
            }
            let busy = match (active, rect) {
                (true, Some(r)) if scanning() && win::game_in_front() => {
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
        assert_eq!(shrink(2160), 2);
        assert_eq!(shrink(1080), 1);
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

    /// 手動驗證按鈕偵測：BUTTON_RAW=<BGRA 原始檔> BUTTON_SIZE=1500x1072，cargo test button_raw -- --ignored --nocapture
    #[test]
    #[ignore]
    fn button_raw() {
        let px = std::fs::read(std::env::var("BUTTON_RAW").unwrap()).unwrap();
        let size = std::env::var("BUTTON_SIZE").unwrap();
        let (w, h) = size.split_once('x').unwrap();
        let (w, h): (u32, u32) = (w.parse().unwrap(), h.parse().unwrap());
        println!("整張：{}", has_button(&px, w, h, h));
    }

    /// 合成 w×h 的 BGRA：底色深藍灰，(x0,y0) 起畫 bw×bh 的按鈕藍。
    fn image(w: u32, h: u32, rect: Option<(u32, u32, u32, u32)>, color: [u8; 3]) -> Vec<u8> {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = rect.is_some_and(|(x0, y0, bw, bh)| x >= x0 && x < x0 + bw && y >= y0 && y < y0 + bh);
                let [b, g, r] = if inside { color } else { [97, 79, 66] };
                px.extend_from_slice(&[b, g, r, 255]);
            }
        }
        px
    }

    #[test]
    fn button_colors() {
        assert!(is_button_blue(139, 116, 24)); // 填色暗的一端（BGR）
        assert!(is_button_blue(243, 221, 38)); // 亮的一端
        assert!(is_button_blue(208, 168, 79)); // 上緣
        assert!(!is_button_blue(97, 79, 66)); // 地圖的深藍灰
        assert!(!is_button_blue(150, 88, 69)); // 偏紫的地面
        assert!(!is_button_blue(221, 234, 217)); // 白色邊框
        assert!(!is_button_blue(109, 163, 184)); // 金色外框
        assert!(!is_button_blue(130, 200, 60)); // 綠色
    }

    #[test]
    fn detects_button() {
        let blue = [200, 170, 35];
        // 1080p 的截圖範圍 768×270：按鈕 228×60
        assert!(has_button(&image(768, 270, Some((270, 150, 228, 60)), blue), 768, 270, 1080));
        // HUD 縮小一半也要抓得到
        assert!(has_button(&image(768, 270, Some((270, 150, 114, 30)), blue), 768, 270, 1080));
        assert!(!has_button(&image(768, 270, None, blue), 768, 270, 1080));
        // 細長的藍線（技能特效之類）不算
        assert!(!has_button(&image(768, 270, Some((100, 100, 500, 10)), blue), 768, 270, 1080));
        // 小藍點不算
        assert!(!has_button(&image(768, 270, Some((100, 100, 40, 40)), blue), 768, 270, 1080));
    }

    /// 一場的時間軸：秒 → 毫秒。
    const S: f64 = 1000.0;

    #[test]
    fn opening_scans_until_picked() {
        let mut s = Scan::default();
        s.update(true, false, 0.0);
        assert!(!s.scanning(1.0 * S)); // 還沒有按鈕
        s.button(true, 2.0 * S); // 3 級，按鈕出現
        assert!(s.scanning(3.0 * S));
        s.picked(10.0 * S);
        s.button(true, 11.0 * S); // 重金屬地圖：還有一排金屬卡
        assert!(s.scanning(12.0 * S));
        s.picked(15.0 * S);
        assert!(!s.scanning(20.0 * S)); // 按鈕消失
    }

    #[test]
    fn lane_waits_for_death() {
        let mut s = Scan::default();
        s.update(true, false, 0.0);
        s.button(true, 1.0 * S);
        s.picked(5.0 * S);
        // 7 級在線上：按鈕亮著也不截
        for t in 100..130 {
            s.button(true, t as f64 * S);
            assert!(!s.scanning(t as f64 * S + 1.0));
        }
        s.update(true, true, 130.0 * S); // 死了
        assert!(s.scanning(130.5 * S));
        s.update(true, false, 160.0 * S); // 沒選就復活：再看一陣子
        s.button(true, 164.0 * S);
        assert!(s.scanning(165.0 * S));
        s.button(true, 175.0 * S);
        assert!(!s.scanning(175.0 * S)); // 走出泉水了
    }

    #[test]
    fn death_without_button_skips() {
        let mut s = Scan::default();
        s.update(true, false, 0.0);
        s.button(true, 1.0 * S);
        s.picked(5.0 * S);
        s.update(true, true, 100.0 * S); // 死了但沒得選
        assert!(!s.scanning(101.0 * S));
    }

    #[test]
    fn cards_extend_and_reset_between_games() {
        let mut s = Scan::default();
        s.update(true, false, 0.0);
        s.button(true, 0.0);
        s.cards_seen(55.0 * S); // 開場慢慢想
        s.button(true, 65.0 * S);
        assert!(s.scanning(65.0 * S));
        s.update(false, false, 100.0 * S); // 下一場
        assert!(!s.opened && s.button_at.is_none());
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
