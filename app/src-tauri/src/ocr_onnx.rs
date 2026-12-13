//! 海克斯卡名辨識：PP-OCRv6 small 文字辨識模型（ONNX）+ 只在已知卡名裡挑。
//!
//! 不讓模型自己拼出文字，而是拿模型對每個位置輸出的字元機率，算「這一塊是某張卡名」的機率（CTC），
//! 在全部卡名裡挑最高的。模型對某個字只有六成把握也沒關係，正確卡名的總分還是遠高於其他名字
//! （「豪豬」只讀出「豪」、拆字、褪色動畫都認得出來）。
//!
//! 不跑文字偵測：選卡畫面的卡名位置固定（以畫面中心為準，間隔 0.3413 個畫面高），
//! 3 張和 4 張兩種排法各試一次，每個位置切一塊去讀。
//!
//! 模型和 onnxruntime.dll 跟著安裝檔（resources/ocr），執行時才載入 dll。

use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use ort::session::Session;
use ort::value::Tensor;

/// 卡名中心間隔（佔畫面高）：4K 實測 0.192 個畫面寬 = 0.3413 個畫面高。介面跟著畫面高度縮放、置中。
const SPACING: f64 = 0.3413;
/// 每個卡位切多寬（佔畫面高），約一張卡寬。
const CROP_W: f64 = 0.3378;
/// 卡名那一行（佔畫面高）：上緣 0.401、行高 0.019，上下多切一點。
const ROW: (f64, f64) = (0.3875, 0.4225);
/// 卡名上緣、行高（佔畫面高），給覆蓋層擺資訊列。
pub const NAME_TOP: f64 = 0.401;
pub const NAME_H: f64 = 0.019;
/// 平均每個字的對數機率至少這麼高才算讀到卡名。63 張測試截圖：卡名大多在 -2 以內，平常畫面在 -4 以下。
const MIN_PER_CHAR: f32 = -4.0;
/// 或是比第二像的卡名高這麼多。平常畫面的玩家名稱偶爾單格超過 10，但整排都過才算，所以不會誤判。
const MIN_MARGIN: f32 = 10.0;
/// 靠 MIN_MARGIN 過關時，每個字至少還要這麼高。字很糊時所有名字都不像，第一名照樣能領先 10 以上：
/// 4 張卡的畫面用 3 張排法切（每塊跨兩張卡）、翻牌動畫中，實際出現過 -8 ~ -18 卻被當成讀到，
/// 資訊列擺錯位置、名字也錯。真的卡名靠 margin 過關的最低約 -6.3（「法術逬裂」）。
const MIN_PER_CHAR_BY_MARGIN: f32 = -7.0;
/// 模型輸入高度。
const REC_H: usize = 48;
/// 模型檔名（放在 resources/ocr）。
pub const MODEL_FILE: &str = "PP-OCRv6_rec_small.onnx";

pub struct Model {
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
    /// 卡名中心 x（佔畫面寬）。
    pub cx: f64,
    /// 平均每個字的對數機率（越接近 0 越確定）。
    pub per_char: f32,
    /// 比第二像的卡名高多少（對數機率）。字讀得不清楚（per_char 低）但只有這個名字說得通時也很大。
    pub margin: f32,
}

impl Slot {
    pub fn ok(&self) -> bool {
        self.per_char >= MIN_PER_CHAR || (self.margin >= MIN_MARGIN && self.per_char >= MIN_PER_CHAR_BY_MARGIN)
    }

    /// 字讀得清楚（不用靠 margin）。
    fn clean(&self) -> bool {
        self.per_char >= MIN_PER_CHAR
    }
}

/// 一種排法讀到的卡：卡名不重複、每格都過才算數，回傳平均每字分數（越高越可信）。
fn layout_score(slots: &[Slot]) -> Option<f32> {
    let distinct = slots.iter().enumerate().all(|(i, a)| slots[..i].iter().all(|b| b.name != a.name));
    (distinct && slots.iter().all(Slot::ok)).then(|| slots.iter().map(|s| s.per_char).sum::<f32>() / slots.len() as f32)
}

/// 依序試每種排法（3 張、4 張）。第一種每格都讀得清楚就直接用（大多數情況，只跑一次模型）；
/// 不然每種都試，挑平均分數高的。用錯排法時每格分數會掉到 -8 以下，切對的接近 0，一比就知道是幾張。
fn pick_layout(mut layouts: impl Iterator<Item = anyhow::Result<Vec<Slot>>>, tried: &mut Vec<Slot>) -> anyhow::Result<Option<Vec<Slot>>> {
    let mut best: Option<(f32, Vec<Slot>)> = None;
    let mut first = true;
    while let Some(slots) = layouts.next() {
        let slots = slots?;
        if tried.is_empty() {
            *tried = slots.clone();
        }
        if let Some(score) = layout_score(&slots) {
            if first && slots.iter().all(Slot::clean) {
                return Ok(Some(slots));
            }
            if best.as_ref().is_none_or(|b| score > b.0) {
                best = Some((score, slots));
            }
        }
        first = false;
    }
    Ok(best.map(|b| b.1))
}

/// 一張截圖的結果：排法通過時是讀到的卡（由左到右），沒通過時是 None。
pub struct Read {
    pub cards: Option<Vec<Slot>>,
    /// 3 張排法每個卡位讀到的（查漏讀用）。
    pub tried: Vec<Slot>,
    pub ms: f64,
}

pub fn init(dir: &Path) -> anyhow::Result<ort::environment::Environment> {
    Ok(ort::init_from(dir.join("onnxruntime.dll"))?.with_name("argus").build()?)
}

impl Model {
    pub fn load(env: &ort::environment::Environment, path: &Path, names: &[String]) -> anyhow::Result<Model> {
        let sess = Session::builder(env)?
            .with_optimization_level(ort::session::builder::GraphOptimizationLevel::All)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .with_intra_threads(1)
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
        Ok(Model { sess, classes, cands })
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
    fn slot(&self, lp: &[f32], t: usize, cx: f64) -> Slot {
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
        Slot { name: name.clone(), cx, per_char: best.0 / e.len() as f32, margin: best.0 - second }
    }

    /// 截圖（BGRA，由上而下）是遊戲畫面 (bx, by) 開始的一塊；遊戲畫面 gw×gh。
    #[allow(clippy::too_many_arguments)]
    pub fn read(&mut self, px: &[u8], pw: u32, ph: u32, bx: f64, by: f64, gw: f64, gh: f64) -> anyhow::Result<Read> {
        let start = Instant::now();
        let mut tried = Vec::new();
        let layouts = [&[-1.0, 0.0, 1.0][..], &[-1.5, -0.5, 0.5, 1.5][..]].into_iter().map(|layout| {
            // 同一種排法每塊一樣大，一起丟給模型
            let mut batch = Vec::new();
            let mut w = 0;
            let mut centers = Vec::new();
            for &k in layout {
                let gx = gw / 2.0 + k * SPACING * gh;
                centers.push(gx / gw);
                let cx = gx - bx;
                let (x0, x1) = (cx - CROP_W * gh / 2.0, cx + CROP_W * gh / 2.0);
                let (y0, y1) = (ROW.0 * gh - by, ROW.1 * gh - by);
                let (chw, cw) = crop_resize(px, pw, ph, x0, y0, x1, y1);
                w = cw;
                batch.extend(chw);
            }
            let (t, lp) = self.logp(batch, layout.len(), w)?;
            let per = lp.len() / layout.len();
            Ok((0..layout.len()).map(|i| self.slot(&lp[i * per..(i + 1) * per], t, centers[i])).collect())
        });
        let cards = pick_layout(layouts, &mut tried)?;
        Ok(Read { cards, tried, ms: crate::perf::ms_since(start) })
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

/// 全部海克斯名稱（static/augments_zh_tw.json，跟 static_data 一樣：nameTRA，空的用 simpleNameTRA；去掉重複）。
pub fn augment_names(data_dir: &Path) -> Vec<String> {
    let Ok(text) = std::fs::read_to_string(data_dir.join("static").join("augments_zh_tw.json")) else { return vec![] };
    let Ok(v) = serde_json::from_str::<Vec<serde_json::Value>>(&text) else { return vec![] };
    let name = |a: &serde_json::Value| {
        let n = a["nameTRA"].as_str().filter(|s| !s.is_empty());
        n.or(a["simpleNameTRA"].as_str()).filter(|s| !s.is_empty()).map(str::to_owned)
    };
    let mut names: Vec<String> = v.iter().filter_map(name).collect();
    names.sort();
    names.dedup();
    names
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

    fn row(v: &[(&str, f32, f32)]) -> Vec<Slot> {
        v.iter().map(|&(n, p, m)| Slot { name: n.into(), cx: 0.0, per_char: p, margin: m }).collect()
    }

    fn names(v: &Option<Vec<Slot>>) -> Vec<String> {
        v.iter().flatten().map(|s| s.name.clone()).collect()
    }

    #[test]
    fn margin_alone_needs_readable_text() {
        // 12/12 01:31:25：4 張卡的畫面用 3 張排法讀成這樣，被當成讀到
        assert!(layout_score(&row(&[("虹吸", -8.2, 34.0), ("能力值！", -5.1, 29.0), ("亮起來！", -7.2, 16.0)])).is_none());
        // 真的卡名，靠 margin 過關（12/11 00:32:32）
        assert!(layout_score(&row(&[("崛起", -0.2, 34.0), ("法術逬裂", -6.3, 28.0), ("死亡之舞", -0.1, 21.0)])).is_some());
    }

    #[test]
    fn picks_four_cards_when_three_only_pass_by_margin() {
        // 假設 3 張排法剛好每格都還在 -7 以內，靠 margin 過關：還是要試 4 張排法，挑分數高的
        let three = row(&[("虹吸", -6.5, 30.0), ("大法師", -6.0, 14.0), ("炮灰", -6.8, 17.0)]);
        let four = row(&[("虹吸", -0.0, 35.0), ("純粹 - 法師", -0.6, 30.0), ("雙響炮", -1.0, 30.0), ("巫妖思維", -0.0, 19.0)]);
        let mut tried = vec![];
        let got = pick_layout([Ok(three.clone()), Ok(four)].into_iter(), &mut tried).unwrap();
        assert_eq!(names(&got), ["虹吸", "純粹 - 法師", "雙響炮", "巫妖思維"]);
        assert_eq!(tried.len(), 3);
    }

    #[test]
    fn clean_three_cards_skip_the_four_card_layout() {
        let three = row(&[("豪豬", -0.2, 37.0), ("質變：稜鏡", -0.1, 30.0), ("暗夜潛行", -0.0, 41.0)]);
        let mut tried = vec![];
        let second = std::iter::once_with(|| -> anyhow::Result<Vec<Slot>> { panic!("不該跑 4 張排法") });
        let got = pick_layout(std::iter::once(Ok(three)).chain(second), &mut tried).unwrap();
        assert_eq!(names(&got), ["豪豬", "質變：稜鏡", "暗夜潛行"]);
    }

    #[test]
    fn neither_layout_passes() {
        let a = row(&[("巨人", -9.5, 2.0), ("幻象", -9.0, 2.0), ("巨人", -8.8, 2.0)]);
        let b = row(&[("回春", -9.0, 1.0), ("巨人", -9.0, 1.0), ("刺刺", -9.0, 1.0), ("野火", -9.0, 1.0)]);
        let mut tried = vec![];
        assert!(pick_layout([Ok(a), Ok(b)].into_iter(), &mut tried).unwrap().is_none());
        assert_eq!(tried[1].name, "幻象");
    }

    #[test]
    fn resize_keeps_flat_color() {
        let px = vec![100u8; 20 * 10 * 4];
        let (out, w) = crop_resize(&px, 20, 10, 0.0, 0.0, 20.0, 10.0);
        assert_eq!(w, 96);
        assert!(out.iter().all(|v| (v - (100.0 / 127.5 - 1.0)).abs() < 1e-4));
    }
}
