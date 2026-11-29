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

/// 截圖範圍（佔遊戲畫面的比例）：選卡在畫面中間，左右留邊、上下避開技能列和頂部計分板。
const AREA: [f64; 4] = [0.08, 0.12, 0.84, 0.66];
/// 上次有讀到中文就密一點看（選卡中、重骰會換卡），沒有就鬆一點，省 CPU。
const FAST: Duration = Duration::from_millis(500);
const SLOW: Duration = Duration::from_millis(1200);

/// 主迴圈在遊戲是大亂鬥：混亂、覆蓋層顯示中時設 true。
pub static ACTIVE: AtomicBool = AtomicBool::new(false);
/// 遊戲畫面在螢幕上的位置（實體像素），主迴圈擺放覆蓋層時更新。
pub static RECT: std::sync::Mutex<Option<(i32, i32, u32, u32)>> = std::sync::Mutex::new(None);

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
        unsafe {
            let _ = SetWindowDisplayAffinity(HWND(hwnd as _), WDA_EXCLUDEFROMCAPTURE);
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
                (true, Some(r)) => {
                    let start = Instant::now();
                    let lines: Vec<Line> = win::lines(&engine, r)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|l| cjk_len(&l.text) >= 2)
                        .collect();
                    let ms = crate::perf::ms_since(start);
                    if !lines.is_empty() && last_log.elapsed() >= Duration::from_secs(3) {
                        last_log = Instant::now();
                        let texts: Vec<&str> = lines.iter().take(12).map(|l| l.text.as_str()).collect();
                        crate::perf::record("augment_ocr", ms, true, serde_json::json!({ "lines": texts }));
                    }
                    let any = !lines.is_empty();
                    if any || !sent_empty {
                        let _ = app.emit_to(crate::live::LABEL, "augment-ocr", &lines);
                        sent_empty = !any;
                    }
                    any
                }
                _ => {
                    if !sent_empty {
                        let _ = app.emit_to(crate::live::LABEL, "augment-ocr", Vec::<Line>::new());
                        sent_empty = true;
                    }
                    false
                }
            };
            std::thread::sleep(if busy { FAST } else { SLOW });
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
    fn counts_cjk() {
        assert_eq!(cjk_len("吸血鬼 123"), 3);
        assert_eq!(cjk_len("abc"), 0);
    }
}
