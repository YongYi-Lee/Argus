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

/// 選卡只在這些等級出現（實測：開場 3 級、7 級、11 級、15 級）。
/// 18 級：重金屬地圖會多一次「金屬」技能強化（末日金屬、力量金屬等，3 級選完一般海克斯後也會接著出一次）。直播資料分不出是不是重金屬地圖
/// （gameMode、mapTerrain 都一樣），所以每場都算；一般地圖 18 級沒有選卡，只是多截一陣子、死掉時多截而已。
const PICK_LEVELS: [u64; 5] = [3, 7, 11, 15, 18];
/// 升到選卡等級後先截多久（開場在泉水就能選）；之後還沒選的話，等死掉（回泉水才能選）時再截。
/// 看到卡時會一直延長，選好卡（覆蓋層通知）就停。
const SCAN_MS: f64 = 60_000.0;
/// 還沒選的海克斯有幾次：升到選卡等級 +1，選好 -1。不在遊戲時歸零。
static PENDING: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 主迴圈回報：自己是不是死了。
static DEAD: AtomicBool = AtomicBool::new(false);
const SCAN_EXTEND_MS: f64 = 15_000.0;
/// 截圖到什麼時候（now_ms）；平常是 0，完全不截。
static SCAN_UNTIL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// 上次看到的等級；不在遊戲時歸零，下一場（或 Argus 中途打開）第一次看到等級就當作剛升上去。
static LAST_LEVEL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 這次升級跨過幾個選卡等級。Argus 中途打開（last = 0）時前面的大概都選過了，最多算一個。
pub fn crossed_pick_levels(last: u64, now: u64) -> u64 {
    let n = PICK_LEVELS.iter().filter(|&&l| last < l && l <= now).count() as u64;
    if last == 0 { n.min(1) } else { n }
}

/// 主迴圈每秒回報等級和是否死亡（不在遊戲時回報 0）。升到選卡等級就開始截圖。
pub fn on_level(level: u64, dead: bool) {
    let last = LAST_LEVEL.swap(level, Ordering::Relaxed);
    DEAD.store(dead, Ordering::Relaxed);
    if level == 0 {
        SCAN_UNTIL.store(0, Ordering::Relaxed);
        PENDING.store(0, Ordering::Relaxed);
    } else {
        let n = crossed_pick_levels(last, level);
        if n > 0 {
            PENDING.fetch_add(n, Ordering::Relaxed);
            extend_scan(SCAN_MS);
        }
    }
}

fn extend_scan(ms: f64) {
    SCAN_UNTIL.fetch_max((now_ms() + ms) as u64, Ordering::Relaxed);
}

fn scanning() -> bool {
    now_ms() < SCAN_UNTIL.load(Ordering::Relaxed) as f64
        || bursting()
        || (PENDING.load(Ordering::Relaxed) > 0 && DEAD.load(Ordering::Relaxed))
}

/// 選好卡後再截多久：重金屬地圖 3 級會連續選兩次（一般海克斯，接著「金屬」技能強化），
/// 第二排卡緊接著出現，馬上停的話就漏掉了。看到卡時 looks_like_cards 會再延長。
const AFTER_PICK_MS: f64 = 8_000.0;

/// 覆蓋層：選好卡了，再截一小段（接著出現的下一排卡）就停；還有沒選的（一次跨兩個選卡等級）就等下次死掉再截。
#[tauri::command]
pub fn ocr_picked() {
    let _ = PENDING.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1));
    SCAN_UNTIL.store((now_ms() + AFTER_PICK_MS) as u64, Ordering::Relaxed);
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
        loop {
            let rect = *RECT.lock().unwrap();
            let busy = match (ACTIVE.load(Ordering::Relaxed), rect) {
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
                        extend_scan(SCAN_EXTEND_MS); // 還在選（慢慢想、重骰）就繼續截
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

    #[test]
    fn pick_levels() {
        assert_eq!(crossed_pick_levels(0, 3), 1); // 開場
        assert_eq!(crossed_pick_levels(0, 9), 1); // Argus 中途打開：前面的大概選過了
        assert_eq!(crossed_pick_levels(6, 7), 1);
        assert_eq!(crossed_pick_levels(10, 12), 1); // 一次升兩級
        assert_eq!(crossed_pick_levels(6, 11), 2); // 跨過兩個選卡等級都沒死
        assert_eq!(crossed_pick_levels(7, 8), 0);
        assert_eq!(crossed_pick_levels(15, 17), 0);
        assert_eq!(crossed_pick_levels(17, 18), 1); // 重金屬地圖的技能強化
        assert_eq!(crossed_pick_levels(18, 19), 0);
        assert_eq!(crossed_pick_levels(3, 3), 0);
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
