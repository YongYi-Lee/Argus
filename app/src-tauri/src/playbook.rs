//! 大亂鬥：混亂的「套路」（拿到哪張海克斯 → 走哪一套 → 出裝 → 別拿什麼），由另一個專案 mayhem-playbook
//! 每天產生、推到 Argus repo 的 `data` 分支。Argus 不用發新版就能拿到新資料。
//!
//! 畫面一律先用本機存檔；背景在啟動時和每 24 小時（跟 OP.GG 一樣）帶 ETag 檢查一次，沒變伺服器回 304，不重新下載。
//! 格式規則見 mayhem-playbook 的 publish.py：只加欄位不改舊欄位，破壞相容才把 `schema` 加 1。
//! 看到比 `SCHEMA` 大的版本就不存、沿用舊檔，畫面提示更新 Argus。

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

const URL: &str = "https://raw.githubusercontent.com/YongYi-Lee/Argus/data/argus.json";
/// 這版 Argus 看得懂的最大 schema。
pub const SCHEMA: u64 = 1;
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// 選角、遊戲中先不抓，過這麼久再看一次。
const RETRY: Duration = Duration::from_secs(600);
/// 抓失敗（斷網、GitHub 掛了）過這麼久再試。
const FAIL_RETRY: Duration = Duration::from_secs(1800);

fn file(dir: &Path) -> PathBuf {
    dir.join("argus.json")
}
fn etag_file(dir: &Path) -> PathBuf {
    dir.join("argus.etag")
}
/// 伺服器上的版本比這版 Argus 新、看不懂時留下的記號（內容是那個 schema）。
fn newer_file(dir: &Path) -> PathBuf {
    dir.join("argus.newer")
}

/// 檢查內容看不看得懂，回傳 schema。
pub fn check(v: &Value) -> Result<u64> {
    let schema = v["schema"].as_u64().context("套路資料沒有 schema")?;
    if schema > SCHEMA {
        bail!("套路資料是 schema {schema}，這版 Argus 只看得懂 {SCHEMA}");
    }
    if !v["champs"].is_object() {
        bail!("套路資料沒有 champs");
    }
    Ok(schema)
}

/// 先寫暫存檔再換名，寫到一半當掉也不會留下壞掉的檔案。
fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// 下載了新的內容。
    Updated,
    /// 伺服器回 304，跟存檔一樣。
    Same,
    /// 伺服器上是看不懂的新格式，沿用舊檔。
    NeedsUpdate(u64),
}

/// 處理伺服器回來的內容：看得懂就存檔，看不懂就留記號、不動舊檔。
pub fn accept(dir: &Path, body: &[u8], etag: Option<&str>) -> Result<Outcome> {
    let v: Value = serde_json::from_slice(body).context("套路資料不是 JSON")?;
    if let Some(s) = v["schema"].as_u64().filter(|&s| s > SCHEMA) {
        std::fs::write(newer_file(dir), s.to_string())?;
        return Ok(Outcome::NeedsUpdate(s));
    }
    check(&v)?;
    write_atomic(&file(dir), body)?;
    match etag {
        Some(e) => std::fs::write(etag_file(dir), e)?,
        None => {
            let _ = std::fs::remove_file(etag_file(dir));
        }
    }
    let _ = std::fs::remove_file(newer_file(dir));
    Ok(Outcome::Updated)
}

pub async fn refresh(dir: &Path) -> Result<Outcome> {
    std::fs::create_dir_all(dir)?;
    let http = reqwest::Client::builder().timeout(Duration::from_secs(60)).build()?;
    let mut req = http.get(URL);
    // 有存檔才帶 ETag，存檔不見了就整份重抓
    if file(dir).exists() {
        if let Ok(e) = std::fs::read_to_string(etag_file(dir)) {
            req = req.header(reqwest::header::IF_NONE_MATCH, e.trim());
        }
    }
    let r = req.send().await?;
    if r.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(Outcome::Same);
    }
    let r = r.error_for_status()?;
    let etag = r.headers().get(reqwest::header::ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let body = r.bytes().await?;
    accept(dir, &body, etag.as_deref())
}

/// 給畫面用：`data` 是存檔（沒有就 null），`newerSchema` 有值代表伺服器上有這版看不懂的新格式。
pub fn load(dir: &Path) -> Result<Value> {
    let newer = std::fs::read_to_string(newer_file(dir)).ok().and_then(|s| s.trim().parse::<u64>().ok());
    let data = match std::fs::read(file(dir)) {
        Ok(b) => {
            let v: Value = serde_json::from_slice(&b).context("套路存檔壞了")?;
            check(&v)?;
            v
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Value::Null,
        Err(e) => return Err(e.into()),
    };
    Ok(json!({ "data": data, "newerSchema": newer }))
}

/// App 開著就一直跑：啟動後先檢查一次，之後每 24 小時一次；選角、遊戲中延後。有新資料就呼叫 `updated`。
pub async fn refresh_loop(dir: PathBuf, updated: impl Fn(), busy: impl Fn() -> bool) {
    tokio::time::sleep(Duration::from_secs(8)).await;
    loop {
        if busy() {
            tokio::time::sleep(RETRY).await;
            continue;
        }
        let start = std::time::Instant::now();
        let r = refresh(&dir).await;
        let ms = crate::perf::ms_since(start);
        let next = match r {
            Ok(o) => {
                let detail = match &o {
                    Outcome::Updated => json!({ "result": "updated" }),
                    Outcome::Same => json!({ "result": "304" }),
                    Outcome::NeedsUpdate(s) => json!({ "result": "newer_schema", "schema": s }),
                };
                crate::perf::record("playbook_refresh", ms, true, detail);
                if o != Outcome::Same {
                    updated();
                }
                EVERY
            }
            Err(e) => {
                crate::perf::record("playbook_refresh", ms, false, json!({ "error": format!("{e:#}") }));
                eprintln!("套路資料更新失敗：{e:#}");
                FAIL_RETRY
            }
        };
        tokio::time::sleep(next).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("argus-playbook-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn saves_known_schema() {
        let d = tmp("known");
        let body = br#"{"schema":1,"generated":"2026-12-04T22:04","champs":{"81":{"augs":{}}}}"#;
        assert_eq!(accept(&d, body, Some("W/\"x\"")).unwrap(), Outcome::Updated);
        let v = load(&d).unwrap();
        assert_eq!(v["data"]["generated"], "2026-12-04T22:04");
        assert!(v["newerSchema"].is_null());
        assert_eq!(std::fs::read_to_string(etag_file(&d)).unwrap(), "W/\"x\"");
    }

    #[test]
    fn newer_schema_keeps_old_file() {
        let d = tmp("newer");
        accept(&d, br#"{"schema":1,"generated":"old","champs":{}}"#, Some("a")).unwrap();
        let r = accept(&d, br#"{"schema":99,"generated":"new","champs":[]}"#, Some("b")).unwrap();
        assert_eq!(r, Outcome::NeedsUpdate(99));
        let v = load(&d).unwrap();
        assert_eq!(v["data"]["generated"], "old");
        assert_eq!(v["newerSchema"], 99);
        // ETag 不換，下次還會再抓一次（升級 Argus 後就能用新格式）
        assert_eq!(std::fs::read_to_string(etag_file(&d)).unwrap(), "a");
    }

    #[test]
    fn rejects_garbage() {
        let d = tmp("garbage");
        assert!(accept(&d, b"<html>", None).is_err());
        assert!(accept(&d, br#"{"schema":1}"#, None).is_err());
        assert!(load(&d).unwrap()["data"].is_null());
    }

    /// 實際打 GitHub：`cargo test --lib playbook::tests::live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn live() {
        let d = tmp("live");
        assert_eq!(refresh(&d).await.unwrap(), Outcome::Updated);
        assert_eq!(refresh(&d).await.unwrap(), Outcome::Same);
        let v = load(&d).unwrap();
        println!("{} 隻英雄，{}", v["data"]["champs"].as_object().unwrap().len(), v["data"]["generated"]);
    }
}
