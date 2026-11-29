//! 操作紀錄（perf.log）：Argus 做的每件事和花多久，一行一筆 JSON，方便之後用腳本分析哪裡慢。
//! 前端的指令呼叫和畫面計算由前端量好、批次丟進來（`perf_log`）；後端自己跑的背景工作在這裡記。
//! 檔案超過 5 MB 就改名成 perf.log.1（只留一份舊的）。

use serde_json::{Map, Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

const MAX_BYTES: u64 = 5 * 1024 * 1024;
static PATH: OnceLock<PathBuf> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

pub fn init(dir: &Path) {
    let _ = PATH.set(dir.join("perf.log"));
}

fn local_time(epoch_ms: Option<i64>) -> String {
    let t = epoch_ms
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|t| t.with_timezone(&chrono::Local))
        .unwrap_or_else(chrono::Local::now);
    t.format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

/// 一筆紀錄：`src` 是誰做的（backend / ui / overlay），`op` 是做什麼，`ms` 花多久，`detail` 其他補充。
fn append(line: &Value) {
    let Some(path) = PATH.get() else { return };
    let _g = LOCK.lock().unwrap();
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(path, path.with_extension("log.1"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

fn entry(t: Option<i64>, src: &str, op: &str, ms: f64, ok: bool, detail: Value) -> Value {
    let mut m = Map::new();
    m.insert("t".into(), local_time(t).into());
    m.insert("src".into(), src.into());
    m.insert("op".into(), op.into());
    m.insert("ms".into(), json!((ms * 10.0).round() / 10.0));
    m.insert("ok".into(), ok.into());
    if !detail.is_null() {
        m.insert("detail".into(), detail);
    }
    Value::Object(m)
}

/// 後端記一筆。
pub fn record(op: &str, ms: f64, ok: bool, detail: Value) {
    append(&entry(None, "backend", op, ms, ok, detail));
}

pub fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

/// 量一個會失敗的非同步工作；失敗時把錯誤寫進 detail.error。
pub async fn timed<T, E: std::fmt::Display>(
    op: &str,
    detail: Value,
    fut: impl Future<Output = Result<T, E>>,
) -> Result<T, E> {
    let start = Instant::now();
    let r = fut.await;
    let ms = ms_since(start);
    match &r {
        Ok(_) => record(op, ms, true, detail),
        Err(e) => {
            let mut d = if detail.is_object() { detail } else { json!({}) };
            d["error"] = format!("{e:#}").chars().take(300).collect::<String>().into();
            record(op, ms, false, d);
        }
    }
    r
}

/// 前端批次丟進來的紀錄：{ t: epoch 毫秒, src, op, ms, ok, detail? }。
#[tauri::command]
pub fn perf_log(entries: Vec<Value>) {
    for e in entries.into_iter().take(500) {
        let s = |k: &str| e.get(k).and_then(Value::as_str).unwrap_or("").chars().take(80).collect::<String>();
        let src = s("src");
        let src = if src.is_empty() { "ui".to_owned() } else { src };
        append(&entry(
            e.get("t").and_then(Value::as_i64),
            &src,
            &s("op"),
            e.get("ms").and_then(Value::as_f64).unwrap_or(0.0),
            e.get("ok").and_then(Value::as_bool).unwrap_or(true),
            e.get("detail").cloned().unwrap_or(Value::Null),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_shape() {
        let e = entry(Some(0), "ui", "list_games", 12.345, true, json!({"n": 3}));
        assert_eq!(e["src"], "ui");
        assert_eq!(e["ms"], 12.3);
        assert_eq!(e["detail"]["n"], 3);
        assert!(entry(None, "backend", "x", 1.0, false, Value::Null).get("detail").is_none());
    }
}
