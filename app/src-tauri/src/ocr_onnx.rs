//! 海克斯卡名辨識（試驗中）：PP-OCRv6 文字辨識模型（ONNX）+ 只在已知卡名裡挑。
//!
//! 跟 Windows OCR 的差別：不讓模型自己拼出文字，而是拿模型對每個位置輸出的字元機率，
//! 算「這一塊是某張卡名」的機率（CTC），在全部卡名裡挑最高的。模型對某個字只有六成把握也沒關係，
//! 正確卡名的總分還是遠高於其他名字（「豪豬」只讀出「豪」、拆字、褪色動畫都認得出來）。
//!
//! 不跑文字偵測：選卡畫面的卡名位置固定（以畫面中心為準，間隔 0.3413 個畫面高），
//! 3 張和 4 張兩種排法各試一次，每個位置切一塊去讀。
//!
//! 現在是「影子模式」：資料夾裡有模型（data_dir/ocr_models）才啟動，每秒截一次圖，
//! small、tiny 兩個模型都跑，結果只記到 perf.log、每次選卡存一張截圖（data_dir/ocr_rounds），
//! 不影響覆蓋層（覆蓋層照舊用 Windows OCR）。跑一段時間比較準確率和耗時再決定要不要換。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ort::session::Session;
use ort::value::Tensor;

/// 卡名中心間隔（佔畫面高）：4K 實測 0.192 個畫面寬 = 0.3413 個畫面高。介面跟著畫面高度縮放、置中。
const SPACING: f64 = 0.3413;
/// 每個卡位切多寬（佔畫面高），約一張卡寬。
const CROP_W: f64 = 0.3378;
/// 卡名那一行（佔畫面高）：上緣 0.401、行高 0.019，上下多切一點。
const ROW: (f64, f64) = (0.3875, 0.4225);
/// 平均每個字的對數機率至少這麼高才算讀到卡名。30 張測試截圖：卡名最低 -3.7，錯位的切塊大多在 -4 以下。
const MIN_PER_CHAR: f32 = -4.0;
/// 或是比第二像的卡名高這麼多（暫定，看影子模式的紀錄再校）。
const MIN_MARGIN: f32 = 10.0;
/// 模型輸入高度。
const REC_H: usize = 48;
/// 每秒截一次。
const TICK: Duration = Duration::from_millis(1000);
/// 這麼久沒讀到卡就算這次選卡結束（重骰動畫只有零點幾秒）。
const ROUND_GAP_MS: f64 = 5000.0;
/// 差一點過門檻的截圖（像卡名卻沒過）最多多久存一張。
const NEAR_EVERY_MS: f64 = 60_000.0;

pub struct Model {
    pub name: &'static str,
    sess: Session,
    /// 模型輸出的類別 → 字（0 是空白 blank）。
    classes: usize,
    /// 卡名和它的類別序列。
    cands: Vec<(String, Vec<usize>)>,
}

/// 一個卡位讀到的結果。
#[derive(Clone, Debug)]
pub struct Slot {
    pub name: String,
    /// 平均每個字的對數機率（越接近 0 越確定）。
    pub per_char: f32,
    /// 比第二像的卡名高多少（對數機率）。字讀得不清楚（per_char 低）但只有這個名字說得通時也很大。
    pub margin: f32,
}

impl Slot {
    fn ok(&self) -> bool {
        self.per_char >= MIN_PER_CHAR || self.margin >= MIN_MARGIN
    }
}

/// 一張截圖的結果：排法通過時是讀到的卡（由左到右），沒通過時是 None。另外回傳最像卡名的那個卡位分數（存「差一點」的截圖用）。
pub struct Read {
    pub cards: Option<Vec<Slot>>,
    pub best: f32,
    /// 3 張排法每個卡位讀到的（查漏讀用）。
    pub tried: Vec<Slot>,
    pub ms: f64,
}

pub fn init(dir: &Path) -> anyhow::Result<ort::environment::Environment> {
    Ok(ort::init_from(dir.join("onnxruntime.dll"))?.with_name("argus").build()?)
}

impl Model {
    pub fn load(env: &ort::environment::Environment, path: &Path, name: &'static str, names: &[String]) -> anyhow::Result<Model> {
        let threads: usize = std::env::var("ARGUS_ONNX_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
        let sess = Session::builder(env)?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::All)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .with_intra_threads(threads)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .commit_from_file(path)?;
        let dict = sess.metadata()?.custom("character").ok_or_else(|| anyhow::anyhow!("模型沒有字典"))?;
        // 類別 0 是 blank，接著字典每一行一個字，最後一個是空白
        let mut idx: HashMap<char, usize> = HashMap::new();
        let mut n = 1;
        for line in dict.lines() {
            if let Some(c) = line.chars().next() {
                idx.entry(c).or_insert(n);
            }
            n += 1;
        }
        let classes = n + 1;
        let cands = names
            .iter()
            .map(|s| (s.clone(), s.chars().filter_map(|c| idx.get(&c).copied()).collect::<Vec<_>>()))
            .filter(|(_, e)| !e.is_empty())
            .collect();
        Ok(Model { name, sess, classes, cands })
    }

    /// 一次讀好幾塊（BGR、已縮到高 48、同樣寬），回傳每塊每個時間點每個類別的對數機率。
    fn logp(&mut self, chw: Vec<f32>, n: usize, w: usize) -> anyhow::Result<(usize, Vec<f32>)> {
        let input = Tensor::from_array(([n, 3, REC_H, w], chw))?;
        let out = self.sess.run(ort::inputs![input])?;
        let (shape, p) = out[0].try_extract_tensor::<f32>()?;
        let t = shape[1] as usize;
        let c = shape[2] as usize;
        anyhow::ensure!(c == self.classes, "類別數不合：{c} vs {}", self.classes);
        Ok((t, p.iter().map(|v| v.max(1e-9).ln()).collect()))
    }

    /// 一個卡位（這塊的對數機率 lp，t×c）：在所有卡名裡挑 CTC 機率最高的。
    fn slot(&self, lp: &[f32], t: usize) -> Slot {
        let c = self.classes;
        let (mut best, mut second) = ((f32::NEG_INFINITY, 0usize), f32::NEG_INFINITY);
        for (i, (_, e)) in self.cands.iter().enumerate() {
            let s = ctc(lp, t, c, e);
            if s > best.0 {
                second = best.0;
                best = (s, i);
            } else if s > second {
                second = s;
            }
        }
        let (name, e) = &self.cands[best.1];
        Slot { name: name.clone(), per_char: best.0 / e.len() as f32, margin: best.0 - second }
    }

    /// 截圖（BGRA，由上而下）是遊戲畫面 (bx, by) 開始的一塊；遊戲畫面 gw×gh。
    #[allow(clippy::too_many_arguments)]
    pub fn read(&mut self, px: &[u8], pw: u32, ph: u32, bx: f64, by: f64, gw: f64, gh: f64) -> Read {
        let start = Instant::now();
        let mut best = f32::NEG_INFINITY;
        let mut cards = None;
        let mut tried = Vec::new();
        for layout in [&[-1.0, 0.0, 1.0][..], &[-1.5, -0.5, 0.5, 1.5][..]] {
            // 同一種排法每塊一樣大，一起丟給模型
            let mut batch = Vec::new();
            let mut w = 0;
            for &k in layout {
                let cx = gw / 2.0 + k * SPACING * gh - bx;
                let (x0, x1) = (cx - CROP_W * gh / 2.0, cx + CROP_W * gh / 2.0);
                let (y0, y1) = (ROW.0 * gh - by, ROW.1 * gh - by);
                let (chw, cw) = crop_resize(px, pw, ph, x0, y0, x1, y1);
                w = cw;
                batch.extend(chw);
            }
            let slots: Vec<Slot> = match self.logp(batch, layout.len(), w) {
                Ok((t, lp)) => {
                    let per = lp.len() / layout.len();
                    (0..layout.len()).map(|i| self.slot(&lp[i * per..(i + 1) * per], t)).collect()
                }
                Err(e) => {
                    crate::perf::record("onnx_error", 0.0, false, serde_json::json!({ "model": self.name, "error": e.to_string() }));
                    return Read { cards: None, best, tried, ms: crate::perf::ms_since(start) };
                }
            };
            best = slots.iter().map(|s| s.per_char).fold(best, f32::max);
            if tried.is_empty() {
                tried = slots.clone();
            }
            let distinct = slots.iter().enumerate().all(|(i, a)| slots[..i].iter().all(|b| b.name != a.name));
            if distinct && slots.iter().all(Slot::ok) {
                cards = Some(slots);
                break;
            }        }
        Read { cards, best, tried, ms: crate::perf::ms_since(start) }
    }
}

/// CTC：這串類別在這段輸出裡的對數機率（所有對齊方式加總）。
fn ctc(lp: &[f32], t: usize, c: usize, lab: &[usize]) -> f32 {
    let l = 2 * lab.len() + 1;
    let ext: Vec<usize> = (0..l).map(|s| if s % 2 == 1 { lab[s / 2] } else { 0 }).collect();
    let add = |a: f32, b: f32| {
        if a == f32::NEG_INFINITY {
            b
        } else if b == f32::NEG_INFINITY {
            a
        } else {
            let m = a.max(b);
            m + ((a - m).exp() + (b - m).exp()).ln()
        }
    };
    let mut a = vec![f32::NEG_INFINITY; l];
    a[0] = lp[0];
    if l > 1 {
        a[1] = lp[ext[1]];
    }
    let mut b = vec![f32::NEG_INFINITY; l];
    for ti in 1..t {
        let row = &lp[ti * c..(ti + 1) * c];
        for s in 0..l {
            let mut v = a[s];
            if s >= 1 {
                v = add(v, a[s - 1]);
            }
            if s >= 2 && ext[s] != 0 && ext[s] != ext[s - 2] {
                v = add(v, a[s - 2]);
            }
            b[s] = v + row[ext[s]];
        }
        std::mem::swap(&mut a, &mut b);
    }
    if l > 1 { add(a[l - 1], a[l - 2]) } else { a[0] }
}

/// 從 BGRA 截圖切出 (x0,y0)-(x1,y1)（截圖像素，超出範圍補黑），縮到高 48，
/// 轉成模型要的 CHW（B、G、R 三個通道，值 -1..1）。縮小用三角濾波（跟 Pillow 的 BILINEAR 一樣會平均）。
fn crop_resize(px: &[u8], pw: u32, ph: u32, x0: f64, y0: f64, x1: f64, y1: f64) -> (Vec<f32>, usize) {
    let (cw, ch) = ((x1 - x0).round().max(1.0) as usize, (y1 - y0).round().max(1.0) as usize);
    let (ox, oy) = (x0.round() as i64, y0.round() as i64);
    let get = |x: usize, y: usize, k: usize| -> f32 {
        let (sx, sy) = (ox + x as i64, oy + y as i64);
        if sx < 0 || sy < 0 || sx >= pw as i64 || sy >= ph as i64 {
            0.0
        } else {
            px[((sy as usize) * pw as usize + sx as usize) * 4 + k] as f32
        }
    };
    let w = ((cw as f64 * REC_H as f64 / ch as f64).round() as usize).max(16);
    // 先縮高（每欄），再縮寬
    let wy = weights(ch, REC_H);
    let wx = weights(cw, w);
    let mut mid = vec![0f32; 3 * REC_H * cw];
    for (oy_, ws) in wy.iter().enumerate() {
        for x in 0..cw {
            for k in 0..3 {
                mid[(k * REC_H + oy_) * cw + x] = ws.iter().map(|&(i, f)| get(x, i, k) * f).sum();
            }
        }
    }
    let mut out = vec![0f32; 3 * REC_H * w];
    for k in 0..3 {
        for y in 0..REC_H {
            let row = &mid[(k * REC_H + y) * cw..(k * REC_H + y + 1) * cw];
            for (ox_, ws) in wx.iter().enumerate() {
                let v: f32 = ws.iter().map(|&(i, f)| row[i] * f).sum();
                out[(k * REC_H + y) * w + ox_] = v / 127.5 - 1.0;
            }
        }
    }
    (out, w)
}

/// 三角濾波權重：輸出每一格取哪些輸入格、各佔多少。
fn weights(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let scale = src as f64 / dst as f64;
    let support = scale.max(1.0);
    (0..dst)
        .map(|i| {
            let center = (i as f64 + 0.5) * scale;
            let lo = ((center - support).floor().max(0.0)) as usize;
            let hi = ((center + support).ceil() as usize).min(src);
            let mut ws: Vec<(usize, f32)> = (lo..hi)
                .map(|j| (j, (1.0 - ((j as f64 + 0.5 - center) / support).abs()).max(0.0) as f32))
                .filter(|&(_, f)| f > 0.0)
                .collect();
            let sum: f32 = ws.iter().map(|w| w.1).sum();
            if sum > 0.0 {
                ws.iter_mut().for_each(|w| w.1 /= sum);
            }
            ws
        })
        .collect()
}

/// 全部海克斯名稱（static/augments_zh_tw.json 的 nameTRA，去掉重複）。
pub fn augment_names(data_dir: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(data_dir.join("static").join("augments_zh_tw.json")) else { return vec![] };
    let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else { return vec![] };
    let mut names: Vec<String> = v.iter().filter_map(|a| a["nameTRA"].as_str()).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    names.sort();
    names.dedup();
    names
}

/// 兩個模型（small、tiny）。資料夾裡沒有模型就回 None。
pub fn load_models(data_dir: &Path) -> Option<(ort::environment::Environment, Vec<Model>)> {
    let dir = data_dir.join("ocr_models");
    if !dir.join("onnxruntime.dll").exists() {
        return None;
    }
    let names = augment_names(data_dir);
    let fail = |e: anyhow::Error| {
        crate::perf::record("onnx_error", 0.0, false, serde_json::json!({ "error": e.to_string() }));
    };
    let env = init(&dir).map_err(fail).ok()?;
    let mut models = Vec::new();
    for (file, name) in [("PP-OCRv6_rec_small.onnx", "small"), ("PP-OCRv6_rec_tiny.onnx", "tiny")] {
        match Model::load(&env, &dir.join(file), name, &names) {
            Ok(m) => models.push(m),
            Err(e) => fail(e),
        }
    }
    crate::perf::record("onnx_init", 0.0, !models.is_empty(), serde_json::json!({ "models": models.iter().map(|m| m.name).collect::<Vec<_>>(), "names": names.len() }));
    (!models.is_empty()).then_some((env, models))
}

/// 一次選卡（從讀到卡到 ROUND_GAP_MS 都沒讀到）：留分數最低（最難）的那張截圖。
struct Round {
    last_seen: f64,
    /// (截圖, 寬, 高, small 最低分, 各模型讀到的卡名)
    worst: Option<(Vec<u8>, u32, u32, f32, String)>,
}

/// 影子模式主迴圈：每秒截圖讀一次，記錄、存截圖。不影響覆蓋層。
#[cfg(windows)]
pub fn spawn(data_dir: PathBuf) {
    std::thread::spawn(move || {
        let Some((_env, mut models)) = load_models(&data_dir) else { return };
        let out_dir = data_dir.join("ocr_rounds");
        let _ = std::fs::create_dir_all(out_dir.join("near"));
        let mut last_key = String::new();
        let mut round: Option<Round> = None;
        let mut last_near = 0.0;
        // 每分鐘一筆統計：幾張、各模型平均和最慢耗時、讀到卡幾次
        let mut stat_at = Instant::now();
        let mut frames = 0u32;
        let mut stats: Vec<(f64, f64, u32)> = vec![(0.0, 0.0, 0); models.len()];
        loop {
            std::thread::sleep(TICK);
            let now = crate::ocr::now_ms();
            if round.as_ref().is_some_and(|r| now - r.last_seen > ROUND_GAP_MS)
                && let Some(r) = round.take()
            {
                save_round(&out_dir, r);
            }
            if stat_at.elapsed() >= Duration::from_secs(60) {
                if frames > 0 {
                    let d: serde_json::Map<String, serde_json::Value> = models
                        .iter()
                        .zip(&stats)
                        .map(|(m, s)| (m.name.to_string(), serde_json::json!({ "avg_ms": (s.0 / frames as f64 * 10.0).round() / 10.0, "max_ms": (s.1 * 10.0).round() / 10.0, "cards": s.2 })))
                        .collect();
                    crate::perf::record("onnx_stats", 0.0, true, serde_json::json!({ "frames": frames, "models": d }));
                }
                stat_at = Instant::now();
                frames = 0;
                stats.iter_mut().for_each(|s| *s = (0.0, 0.0, 0));
            }
            let Some(crate::ocr::Band { px, w, h, x: bx, y: by, gw, gh }) = crate::ocr::capture_for_onnx() else { continue };
            frames += 1;
            let reads: Vec<Read> = models.iter_mut().map(|m| m.read(&px, w, h, bx, by, gw, gh)).collect();
            for (s, r) in stats.iter_mut().zip(&reads) {
                s.0 += r.ms;
                s.1 = s.1.max(r.ms);
                s.2 += r.cards.is_some() as u32;
            }
            let names = |r: &Read| r.cards.as_ref().map(|c| c.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join("-"));
            let any = reads.iter().any(|r| r.cards.is_some());
            // 讀到的卡變了才記（重骰、新的一輪、卡不見）
            let key: String = reads.iter().map(|r| names(r).unwrap_or_default()).collect::<Vec<_>>().join("|");
            if key != last_key {
                let d: serde_json::Map<String, serde_json::Value> = models
                    .iter()
                    .zip(&reads)
                    .map(|(m, r)| {
                        let v = match &r.cards {
                            Some(c) => serde_json::json!({
                                "cards": c.iter().map(|s| &s.name).collect::<Vec<_>>(),
                                "score": c.iter().map(|s| (s.per_char * 100.0).round() / 100.0).collect::<Vec<_>>(),
                                "margin": c.iter().map(|s| s.margin.round()).collect::<Vec<_>>(),
                                "ms": (r.ms * 10.0).round() / 10.0,
                            }),
                            // 沒過：3 張排法每個卡位最像哪張、分數、領先第二名多少
                            None => serde_json::json!({
                                "cards": null,
                                "tried": r.tried.iter().map(|s| format!("{} {:.1}/{:.0}", s.name, s.per_char, s.margin)).collect::<Vec<_>>(),
                                "ms": (r.ms * 10.0).round() / 10.0,
                            }),
                        };
                        (m.name.to_string(), v)
                    })
                    .collect();
                crate::perf::record("onnx_cards", 0.0, true, serde_json::Value::Object(d));
                last_key = key;
            }
            if any {
                let worst_now = reads[0].cards.as_ref().map(|c| c.iter().map(|s| s.per_char).fold(0.0, f32::min)).unwrap_or(f32::NEG_INFINITY);
                let label = models.iter().zip(&reads).map(|(m, r)| format!("{}={}", m.name, names(r).unwrap_or_else(|| "無".into()))).collect::<Vec<_>>().join("_");
                let r = round.get_or_insert(Round { last_seen: now, worst: None });
                r.last_seen = now;
                if r.worst.as_ref().is_none_or(|w| worst_now < w.3) {
                    r.worst = Some((px, w, h, worst_now, label));
                }
            } else if reads.iter().any(|r| r.tried.iter().any(Slot::ok)) && now - last_near > NEAR_EVERY_MS {
                // 有卡位像卡名、排法卻沒過：可能是漏讀，也可能是平常畫面差點被當成卡，存起來校門檻
                last_near = now;
                let label = models.iter().zip(&reads).map(|(m, r)| format!("{}{:.1}", m.name, r.best)).collect::<Vec<_>>().join("_");
                write_bmp(&out_dir.join("near"), &label, &px, w, h);
            }
        }
    });
}

fn save_round(dir: &Path, r: Round) {
    if let Some((px, w, h, _, label)) = r.worst {
        write_bmp(dir, &label, &px, w, h);
    }
}

fn write_bmp(dir: &Path, label: &str, px: &[u8], w: u32, h: u32) {
    let safe: String = label.chars().filter(|c| !r#"\/:*?"<>|"#.contains(*c)).take(120).collect();
    let name = format!("{}_{safe}.bmp", chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let ok = std::fs::write(dir.join(&name), crate::ocr::bmp_bytes(px, w, h)).is_ok();
    crate::perf::record("onnx_saved", 0.0, ok, serde_json::json!({ "file": name }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_prefers_the_right_label() {
        // 3 個時間點、3 個類別（0 = blank）：明顯是 1、2
        let p = [[0.1, 0.8, 0.1], [0.8, 0.1, 0.1], [0.1, 0.1, 0.8]];
        let lp: Vec<f32> = p.iter().flatten().map(|v: &f32| v.ln()).collect();
        assert!(ctc(&lp, 3, 3, &[1, 2]) > ctc(&lp, 3, 3, &[2, 1]));
        assert!(ctc(&lp, 3, 3, &[1, 2]) > ctc(&lp, 3, 3, &[1]));
    }

    #[test]
    fn resize_keeps_flat_color() {
        let px = vec![100u8; 20 * 10 * 4];
        let (out, w) = crop_resize(&px, 20, 10, 0.0, 0.0, 20.0, 10.0);
        assert_eq!(w, 96);
        assert!(out.iter().all(|v| (v - (100.0 / 127.5 - 1.0)).abs() < 1e-4));
    }

    /// 拿標好答案的截圖（ocr_miss 存下來的那一條）測準確率：
    /// OCR_MODELS=<放模型和 dll 的資料夾> OCR_NAMES=<augments_zh_tw.json 所在的 data_dir> OCR_LABELS=<labels.txt> OCR_DIR=<bmp 資料夾>
    /// cargo test --lib onnx_labels -- --ignored --nocapture
    /// labels.txt 每行一張（照檔名排序），卡名用逗號隔開，看不到的卡寫 ?
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn onnx_labels() {
        let v = |k: &str| PathBuf::from(std::env::var(k).unwrap());
        let env = init(&v("OCR_MODELS")).unwrap();
        let names = augment_names(&v("OCR_NAMES"));
        let labels = std::fs::read_to_string(v("OCR_LABELS")).unwrap();
        let mut files: Vec<_> = std::fs::read_dir(v("OCR_DIR")).unwrap().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "bmp")).collect();
        files.sort();
        for (file, name) in [("PP-OCRv6_rec_small.onnx", "small"), ("PP-OCRv6_rec_tiny.onnx", "tiny")] {
            let mut m = Model::load(&env, &v("OCR_MODELS").join(file), name, &names).unwrap();
            let (mut ok, mut tot, mut ms) = (0, 0, Vec::new());
            for (f, lab) in files.iter().zip(labels.lines()) {
                let b = std::fs::read(f).unwrap();
                let w = i32::from_le_bytes(b[18..22].try_into().unwrap()) as u32;
                let h = i32::from_le_bytes(b[22..26].try_into().unwrap()).unsigned_abs();
                // 截圖是 4K 遊戲畫面的 AREA 那一條
                let r = m.read(&b[54..], w, h, 0.15 * 3840.0, 0.37 * 2160.0, 3840.0, 2160.0);
                ms.push(r.ms);
                let want: Vec<&str> = lab.split(',').collect();
                let tried: Vec<String> = r.tried.iter().map(|s| format!("{}{:.1}/{:.0}", s.name, s.per_char, s.margin)).collect();
                let got: Vec<String> = r.cards.map(|c| c.into_iter().map(|s| s.name).collect()).unwrap_or_default();
                for (i, n) in want.iter().enumerate() {
                    if *n == "?" {
                        continue;
                    }
                    tot += 1;
                    if got.get(i).is_some_and(|g| g == n) {
                        ok += 1;
                    } else {
                        println!("  {name} {}: 要 {n}，讀到 {got:?}（3 張排法：{tried:?}）", f.file_name().unwrap().to_string_lossy());
                    }
                }
            }
            ms.sort_by(f64::total_cmp);
            println!("{name}: {ok}/{tot}，每張截圖 {:.1} ms（中位數）", ms[ms.len() / 2]);
        }
    }
}
