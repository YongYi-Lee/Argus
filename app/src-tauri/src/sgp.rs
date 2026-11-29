//! SGP：Riot 客戶端自己用的後端，用客戶端的 entitlements token 驗證（非官方介面）。
//! 2026-11-28 台服實測：戰績列表主機是 apse1-red，不是 tw2-red；每頁最多 200 場；
//! 只能翻到最近 1000 場（startIndex 1000 以後一律 0 場）；DETAILS 就是時間軸。

use crate::lcu::Lcu;
use anyhow::{Result, anyhow, bail};
use serde::Deserialize;
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

pub const PAGE_SIZE: u32 = 200;
pub const MAX_GAMES: u32 = 1000;
/// 兩次 SGP 請求之間至少隔這麼久（用的是使用者的登入身分，不要打太快）。
const MIN_INTERVAL: Duration = Duration::from_millis(350);
const MAX_RETRIES: u32 = 3;

/// 地區 → 戰績主機。只放實測過的。
pub fn host_for(region: &str) -> Option<&'static str> {
    match region.to_ascii_uppercase().as_str() {
        "TW2" => Some("https://apse1-red.pp.sgp.pvp.net"),
        _ => None,
    }
}

#[derive(Deserialize)]
struct Token {
    #[serde(rename = "accessToken")]
    access_token: String,
}

#[derive(Deserialize)]
struct RegionLocale {
    region: String,
}

#[derive(Deserialize)]
struct SummaryPage {
    #[serde(default)]
    games: Vec<SummaryGame>,
}

#[derive(Deserialize)]
struct SummaryGame {
    json: Value,
}

pub struct Sgp {
    host: &'static str,
    token: Mutex<String>,
    last: Mutex<Instant>,
    http: reqwest::Client,
}

impl Sgp {
    pub async fn new(lcu: &Lcu) -> Result<Self> {
        let region = lcu.get::<RegionLocale>("/riotclient/region-locale").await?.region;
        let host = host_for(&region).ok_or_else(|| anyhow!("目前只支援台服（客戶端地區是 {region}）"))?;
        let token = lcu.get::<Token>("/entitlements/v1/token").await?.access_token;
        // 不設總時間逾時：一頁 200 場有十幾 MB，網路慢時 30 秒下載不完。
        // read_timeout 是「多久沒收到任何資料」，慢慢下載不會被切掉。
        let http = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .build()?;
        Ok(Self {
            host,
            token: Mutex::new(token),
            last: Mutex::new(Instant::now() - MIN_INTERVAL),
            http,
        })
    }

    async fn refresh_token(&self, lcu: &Lcu) -> Result<()> {
        *self.token.lock().await = lcu.get::<Token>("/entitlements/v1/token").await?.access_token;
        Ok(())
    }

    async fn throttle(&self) {
        let mut last = self.last.lock().await;
        let wait = MIN_INTERVAL.saturating_sub(last.elapsed());
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        *last = Instant::now();
    }

    async fn get(&self, lcu: &Lcu, url: &str, query: &[(&str, String)]) -> Result<Value> {
        let mut attempt = 0;
        loop {
            self.throttle().await;
            let token = self.token.lock().await.clone();
            let sent = self.http.get(url).bearer_auth(token).query(query).send().await;
            let r = match sent {
                Ok(r) => r,
                Err(e) if is_network(&e) && attempt < MAX_RETRIES => {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_secs(2u64 << attempt)).await;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let status = r.status();
            if status.is_success() {
                match r.json().await {
                    Ok(v) => return Ok(v),
                    Err(e) if is_network(&e) && attempt < MAX_RETRIES => {
                        attempt += 1;
                        tokio::time::sleep(Duration::from_secs(2u64 << attempt)).await;
                        continue;
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            attempt += 1;
            if attempt > MAX_RETRIES {
                bail!("SGP {status}：{url}");
            }
            match status.as_u16() {
                401 | 403 => self.refresh_token(lcu).await?,
                429 | 500..=599 => {
                    let secs = r
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(2u64 << attempt);
                    tokio::time::sleep(Duration::from_secs(secs.min(60))).await;
                }
                _ => bail!("SGP {status}：{url}"),
            }
        }
    }

    /// 一頁戰績，每場是 match-v5 的 info 形狀（10 人完整欄位）。
    pub async fn summary(&self, lcu: &Lcu, puuid: &str, start: u32, count: u32) -> Result<Vec<Value>> {
        let url = format!("{}/match-history-query/v1/products/lol/player/{puuid}/SUMMARY", self.host);
        let v = self.get(lcu, &url, &[("startIndex", start.to_string()), ("count", count.to_string())]).await?;
        let page: SummaryPage = serde_json::from_value(v)?;
        Ok(page.games.into_iter().map(|g| g.json).collect())
    }

    /// 單場時間軸（有 frames）。match_id 形如 `TW2_123`。
    pub async fn timeline(&self, lcu: &Lcu, match_id: &str) -> Result<Value> {
        let url = format!("{}/match-history-query/v1/products/lol/{match_id}/DETAILS", self.host);
        let v = self.get(lcu, &url, &[]).await?;
        Ok(v.get("json").cloned().unwrap_or(v))
    }
}

/// 逾時、連不上、傳到一半斷掉：值得重試。JSON 格式錯之類的不重試。
fn is_network(e: &reqwest::Error) -> bool {
    e.is_timeout() || e.is_connect() || e.is_request() || e.is_body()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tested_regions_have_hosts() {
        assert_eq!(host_for("tw2"), Some("https://apse1-red.pp.sgp.pvp.net"));
        assert_eq!(host_for("KR"), None);
    }
}
