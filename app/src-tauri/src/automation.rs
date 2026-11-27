//! 背景監看客戶端：回報遊戲流程階段，開啟自動接受時在對戰確認出現時馬上接受。
//! 視窗關到系統匣後照樣在跑。

use crate::lcu::Lcu;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

/// 排隊中每 0.5 秒看一次（要在 2 秒內接受），其他時候 2 秒一次。
const FAST: Duration = Duration::from_millis(500);
const SLOW: Duration = Duration::from_secs(2);

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub auto_accept: bool,
}

pub fn load_settings(path: &Path) -> Settings {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save_settings(path: &Path, s: &Settings) -> std::io::Result<()> {
    std::fs::write(path, serde_json::to_string_pretty(s)?)
}

/// 記錄檔：一行一筆，給驗收和除錯用。
pub fn log(dir: &Path, line: &str) {
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("app.log")) {
        let _ = writeln!(f, "{now} {line}");
    }
}

#[derive(Serialize, Clone)]
pub struct PhaseEvent {
    pub phase: String,
}

#[derive(Serialize, Clone)]
pub struct AcceptedEvent {
    /// 從看到對戰確認到送出接受花了幾毫秒
    pub waited_ms: u128,
}

/// 這次看到的對戰確認要不要自動接受。
pub fn should_accept(enabled: bool, ready_check: &Value) -> bool {
    enabled
        && ready_check.get("state").and_then(Value::as_str) == Some("InProgress")
        && ready_check.get("playerResponse").and_then(Value::as_str) == Some("None")
}

pub fn spawn(app: AppHandle, lol_dir: PathBuf, data_dir: PathBuf, enabled: Arc<AtomicBool>, current: Arc<std::sync::Mutex<String>>) {
    tauri::async_runtime::spawn(async move {
        let mut lcu: Option<Lcu> = None;
        let mut last_phase = String::new();
        let mut seen_at: Option<Instant> = None;
        loop {
            if lcu.is_none() {
                lcu = Lcu::connect(&lol_dir).ok();
            }
            let phase = match &lcu {
                Some(l) => match l.get::<String>("/lol-gameflow/v1/gameflow-phase").await {
                    Ok(p) => p,
                    Err(_) => {
                        lcu = None; // 客戶端關了或重開，下一輪重連
                        String::new()
                    }
                },
                None => String::new(),
            };
            if phase != last_phase {
                *current.lock().unwrap() = phase.clone();
                let _ = app.emit("gameflow", PhaseEvent { phase: phase.clone() });
                last_phase = phase.clone();
                if phase != "ReadyCheck" {
                    seen_at = None;
                }
            }
            if phase == "ReadyCheck" {
                let seen = *seen_at.get_or_insert_with(Instant::now);
                if let Some(l) = &lcu {
                    if let Ok(rc) = l.get::<Value>("/lol-matchmaking/v1/ready-check").await {
                        if should_accept(enabled.load(Ordering::Relaxed), &rc) {
                            match l.post("/lol-matchmaking/v1/ready-check/accept").await {
                                Ok(()) => {
                                    let waited_ms = seen.elapsed().as_millis();
                                    log(&data_dir, &format!("自動接受對戰（看到後 {waited_ms} ms）"));
                                    let _ = app.emit("auto-accepted", AcceptedEvent { waited_ms });
                                }
                                Err(e) => log(&data_dir, &format!("自動接受失敗：{e:#}")),
                            }
                        }
                    }
                }
            }
            let fast = matches!(phase.as_str(), "Matchmaking" | "ReadyCheck");
            tokio::time::sleep(if fast { FAST } else { SLOW }).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_only_pending_ready_check_when_enabled() {
        let pending = json!({"state": "InProgress", "playerResponse": "None"});
        assert!(should_accept(true, &pending));
        assert!(!should_accept(false, &pending));
        assert!(!should_accept(true, &json!({"state": "InProgress", "playerResponse": "Accepted"})));
        assert!(!should_accept(true, &json!({"state": "InProgress", "playerResponse": "Declined"})));
        assert!(!should_accept(true, &json!({"state": "Invalid", "playerResponse": "None"})));
    }

    #[test]
    fn settings_round_trip_and_default_off() {
        let dir = std::env::temp_dir().join(format!("lolstats-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert_eq!(load_settings(&path), Settings::default());
        save_settings(&path, &Settings { auto_accept: true }).unwrap();
        assert!(load_settings(&path).auto_accept);
        std::fs::write(&path, "壞掉的檔案").unwrap();
        assert!(!load_settings(&path).auto_accept);
        let _ = std::fs::remove_dir_all(dir);
    }
}
