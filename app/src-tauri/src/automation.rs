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

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub auto_accept: bool,
    /// 遊戲中覆蓋層的三個部分，各自開關，預設都開。
    /// 海克斯選卡資訊列（關掉也不截圖辨識）
    pub overlay_augment: bool,
    /// 下一級點哪個技能
    pub overlay_skill: bool,
    /// 出裝分析
    pub overlay_build: bool,
    /// 這隻英雄全部海克斯的排名表
    pub overlay_rank: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { auto_accept: false, overlay_augment: true, overlay_skill: true, overlay_build: true, overlay_rank: true }
    }
}

impl Settings {
    pub fn any_overlay(&self) -> bool {
        self.overlay_augment || self.overlay_skill || self.overlay_build || self.overlay_rank
    }
}

pub fn load_settings(path: &Path) -> Settings {
    let Some(v) = std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else {
        return Settings::default();
    };
    let mut s: Settings = serde_json::from_value(v.clone()).unwrap_or_default();
    // 舊版只有一個 overlay 開關：新的三個沒寫過的就照舊開關
    if let Some(old) = v.get("overlay").and_then(Value::as_bool) {
        if v.get("overlayAugment").is_none() {
            s.overlay_augment = old;
        }
        if v.get("overlaySkill").is_none() {
            s.overlay_skill = old;
        }
        if v.get("overlayBuild").is_none() {
            s.overlay_build = old;
        }
        if v.get("overlayRank").is_none() {
            s.overlay_rank = old;
        }
    }
    s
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

/// 這次的階段是不是剛打完一場。`played`：上次結束後有沒有進過遊戲（InProgress）。
/// 進過遊戲之後，走到結算以外的階段（EndOfGame、大廳、客戶端關掉…）就算打完；
/// 只在選角就離開（有人閃退）不算。
pub fn game_finished(played: &mut bool, phase: &str) -> bool {
    match phase {
        "InProgress" | "Reconnect" => {
            *played = true;
            false
        }
        "WaitingForStats" | "PreEndOfGame" => false,
        _ => std::mem::take(played),
    }
}

pub fn spawn(
    app: AppHandle,
    lol_dir: PathBuf,
    data_dir: PathBuf,
    enabled: Arc<AtomicBool>,
    current: Arc<std::sync::Mutex<String>>,
    on_game_end: impl Fn() + Send + 'static,
) {
    tauri::async_runtime::spawn(async move {
        let mut lcu: Option<Lcu> = None;
        let mut last_phase = String::new();
        let mut seen_at: Option<Instant> = None;
        let mut played = false;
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
                crate::perf::record("phase", 0.0, true, serde_json::json!({ "from": last_phase, "to": phase }));
                *current.lock().unwrap() = phase.clone();
                let _ = app.emit("gameflow", PhaseEvent { phase: phase.clone() });
                last_phase = phase.clone();
                if phase != "ReadyCheck" {
                    seen_at = None;
                }
                if game_finished(&mut played, &phase) {
                    log(&data_dir, "對局結束，自動更新戰績");
                    on_game_end();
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
                                    crate::perf::record("auto_accept", waited_ms as f64, true, Value::Null);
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
    fn game_finished_once_after_playing() {
        let run = |phases: &[&str]| {
            let mut played = false;
            phases.iter().filter(|p| game_finished(&mut played, p)).count()
        };
        let full = ["Lobby", "Matchmaking", "ReadyCheck", "ChampSelect", "GameStart", "InProgress", "WaitingForStats", "PreEndOfGame", "EndOfGame", "Lobby"];
        assert_eq!(run(&full), 1);
        assert_eq!(run(&["ChampSelect", "Lobby"]), 0); // 選角有人閃退
        assert_eq!(run(&["InProgress", "Reconnect", "InProgress", "EndOfGame"]), 1); // 斷線重連
        assert_eq!(run(&["InProgress", ""]), 1); // 打完直接關客戶端
        assert_eq!(run(&["InProgress", "EndOfGame", "Lobby", "InProgress", "EndOfGame"]), 2);
    }

    #[test]
    fn settings_round_trip_and_default_off() {
        let dir = std::env::temp_dir().join(format!("argus-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        assert_eq!(load_settings(&path), Settings::default());
        assert!(Settings::default().any_overlay());
        std::fs::write(&path, r#"{"autoAccept":true}"#).unwrap(); // 更舊的設定檔沒有 overlay
        assert!(load_settings(&path).overlay_build);
        std::fs::write(&path, r#"{"autoAccept":true,"overlay":false}"#).unwrap(); // 舊版單一開關
        assert!(!load_settings(&path).any_overlay());
        let s = Settings { auto_accept: true, overlay_augment: false, overlay_skill: true, overlay_build: false, overlay_rank: false };
        save_settings(&path, &s).unwrap();
        assert_eq!(load_settings(&path), s);
        std::fs::write(&path, "壞掉的檔案").unwrap();
        assert!(!load_settings(&path).auto_accept);
        let _ = std::fs::remove_dir_all(dir);
    }
}
