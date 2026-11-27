//! 本機客戶端 API（LCU）：只在這台電腦、客戶端開著時能用。
//! 連線資訊先從 LeagueClientUx 的行程參數找，找不到再讀安裝目錄的 lockfile。

use anyhow::{Context, Result, anyhow, bail};
use serde::de::DeserializeOwned;
use std::path::Path;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

pub const DEFAULT_LOL_DIR: &str = r"C:\Riot Games\League of Legends";

#[derive(Clone)]
pub struct Lcu {
    base: String,
    token: String,
    http: reqwest::Client,
}

/// 從命令列參數取出 `--app-port=` 和 `--remoting-auth-token=`。
pub fn parse_cmdline(args: &[String]) -> Option<(u16, String)> {
    let value = |key: &str| args.iter().find_map(|a| a.strip_prefix(key).map(|v| v.trim_matches('"').to_owned()));
    let port = value("--app-port=")?.parse().ok()?;
    let token = value("--remoting-auth-token=")?;
    (!token.is_empty()).then_some((port, token))
}

/// lockfile 格式：`LeagueClient:pid:port:password:https`
pub fn parse_lockfile(text: &str) -> Option<(u16, String)> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() < 5 {
        return None;
    }
    Some((parts[2].parse().ok()?, parts[3].to_owned()))
}

fn discover(lol_dir: &Path) -> Result<(u16, String)> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    for p in sys.processes().values() {
        if !p.name().to_string_lossy().to_lowercase().starts_with("leagueclientux") {
            continue;
        }
        let args: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
        if let Some(found) = parse_cmdline(&args) {
            return Ok(found);
        }
    }
    if let Ok(text) = std::fs::read_to_string(lol_dir.join("lockfile")) {
        if let Some(found) = parse_lockfile(&text) {
            return Ok(found);
        }
    }
    bail!("找不到 LoL 客戶端（沒開，或安裝路徑不是預設）")
}

impl Lcu {
    pub fn connect(lol_dir: &Path) -> Result<Self> {
        let (port, token) = discover(lol_dir)?;
        let http = reqwest::Client::builder()
            .danger_accept_invalid_certs(true) // 客戶端用自簽憑證，只連 127.0.0.1
            .no_proxy()
            .timeout(std::time::Duration::from_secs(10))
            .build()?;
        Ok(Self { base: format!("https://127.0.0.1:{port}"), token, http })
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.send(reqwest::Method::GET, path, &[]).await
    }

    pub async fn get_query<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        self.send(reqwest::Method::GET, path, query).await
    }

    pub async fn post(&self, path: &str) -> Result<()> {
        let r = self
            .http
            .post(format!("{}{path}", self.base))
            .basic_auth("riot", Some(&self.token))
            .send()
            .await
            .with_context(|| format!("連不上客戶端：{path}"))?;
        if !r.status().is_success() {
            return Err(anyhow!("LCU POST {path} → {}", r.status()));
        }
        Ok(())
    }

    async fn send<T: DeserializeOwned>(&self, method: reqwest::Method, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let r = self
            .http
            .request(method, format!("{}{path}", self.base))
            .basic_auth("riot", Some(&self.token))
            .query(query)
            .send()
            .await
            .with_context(|| format!("連不上客戶端：{path}"))?;
        let status = r.status();
        if !status.is_success() {
            return Err(anyhow!("LCU {path} → {status}"));
        }
        Ok(r.json().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_port_and_token_from_cmdline() {
        let args = ["LeagueClientUx.exe", "--riotclient-app-port=1", "--app-port=51234", "--remoting-auth-token=abc-DEF_1"]
            .map(String::from);
        assert_eq!(parse_cmdline(&args), Some((51234, "abc-DEF_1".into())));
    }

    #[test]
    fn missing_token_is_none() {
        assert_eq!(parse_cmdline(&["--app-port=1".to_string()]), None);
    }

    #[test]
    fn reads_lockfile() {
        assert_eq!(parse_lockfile("LeagueClient:1234:50000:pw:https\n"), Some((50000, "pw".into())));
        assert_eq!(parse_lockfile("bad"), None);
    }
}
