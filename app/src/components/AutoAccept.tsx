import { useEffect, useState } from "react";
import { invoke } from "../lib/perf";
import { listen } from "@tauri-apps/api/event";

const PHASES: Record<string, string> = {
  "": "客戶端未開啟",
  None: "大廳",
  Lobby: "組隊中",
  Matchmaking: "列隊中",
  ReadyCheck: "對戰確認",
  ChampSelect: "選角中",
  GameStart: "遊戲載入中",
  InProgress: "遊戲中",
  Reconnect: "等待重新連線",
  WaitingForStats: "結算中",
  PreEndOfGame: "結算中",
  EndOfGame: "結算",
};

interface Settings {
  autoAccept: boolean;
  overlayAugment: boolean;
  overlaySkill: boolean;
  overlayBuild: boolean;
  overlayRank: boolean;
}

type Part = "augment" | "skill" | "build" | "rank";
const PARTS: { part: Part; key: keyof Settings; label: string; tip: string }[] = [
  { part: "augment", key: "overlayAugment", label: "海克斯推薦", tip: "選海克斯時在每張卡上方顯示等級和推薦；關掉也不會截圖辨識" },
  { part: "skill", key: "overlaySkill", label: "技能提示", tip: "提示下一級點哪個技能" },
  { part: "build", key: "overlayBuild", label: "出裝分析", tip: "敵方物理 / 魔法傷害比例和出裝建議" },
  { part: "rank", key: "overlayRank", label: "海克斯排名", tip: "這隻英雄全部海克斯的等級排名，可依稀有度篩選" },
];

export function AutoAccept() {
  const [phase, setPhase] = useState("");
  const [on, setOn] = useState(false);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [last, setLast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    invoke<string>("gameflow_phase").then(setPhase).catch(() => {});
    invoke<Settings>("get_settings").then((s) => (setOn(s.autoAccept), setSettings(s))).catch(() => {});
    const offs = [
      listen<{ phase: string }>("gameflow", (e) => setPhase(e.payload.phase)),
      listen<{ waited_ms: number }>("auto-accepted", (e) =>
        setLast(`${new Date().toLocaleTimeString("zh-TW")} 已自動接受（${(e.payload.waited_ms / 1000).toFixed(1)} 秒）`),
      ),
    ];
    return () => offs.forEach((p) => p.then((f) => f()));
  }, []);

  const toggle = async () => {
    setError(null);
    try {
      setOn((await invoke<Settings>("set_auto_accept", { enabled: !on })).autoAccept);
    } catch (e) {
      setError(String(e));
    }
  };

  const toggleOverlay = async (part: Part, enabled: boolean) => {
    setError(null);
    try {
      setSettings(await invoke<Settings>("set_overlay", { part, enabled }));
    } catch (e) {
      setError(String(e));
    }
  };

  // 海克斯資訊列有問題時，把辨識紀錄和讀錯的截圖打包到下載資料夾，傳給開發者
  const exportLog = async () => {
    setError(null);
    try {
      const path = await invoke<string>("export_ocr_log");
      setLast(`辨識紀錄已存到 ${path}`);
    } catch (e) {
      setError(`匯出失敗：${e}`);
    }
  };

  const respond =(accept: boolean) => invoke("ready_check", { accept }).catch((e) => setError(String(e)));

  return (
    <div className="autobar">
      <span className={phase ? "dot on" : "dot"}>{PHASES[phase] ?? phase}</span>
      <label className="switch" title="排到對戰時自動按接受；關掉視窗縮到系統匣也照樣運作">
        <input type="checkbox" role="switch" className="toggle" checked={on} onChange={toggle} />
        <span>自動接受</span>
      </label>
      {settings && (
        <span className="sub" title="大亂鬥：混亂遊戲中顯示；遊戲要開無邊框或視窗模式">覆蓋層</span>
      )}
      {settings &&
        PARTS.map(({ part, key, label, tip }) => (
          <label key={part} className="switch" title={tip}>
            <input
              type="checkbox"
              role="switch"
              className="toggle"
              checked={settings[key]}
              onChange={(e) => toggleOverlay(part, e.target.checked)}
            />
            <span>{label}</span>
          </label>
        ))}
      {settings && (
        <button title="海克斯資訊列沒出來、認錯卡時按這個，把產生的 zip 傳給開發者" onClick={exportLog}>
          匯出辨識紀錄
        </button>
      )}
      {phase === "ReadyCheck" && (
        <>
          <button onClick={() => respond(true)}>接受</button>
          <button className="danger" onClick={() => respond(false)}>
            拒絕
          </button>
        </>
      )}
      {last && <span className="sub">{last}</span>}
      {error && <span className="error">{error}</span>}
    </div>
  );
}
