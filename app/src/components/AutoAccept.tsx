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
  overlay: boolean;
}

export function AutoAccept() {
  const [phase, setPhase] = useState("");
  const [on, setOn] = useState(false);
  const [overlay, setOverlay] = useState(true);
  const [last, setLast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    invoke<string>("gameflow_phase").then(setPhase).catch(() => {});
    invoke<Settings>("get_settings").then((s) => (setOn(s.autoAccept), setOverlay(s.overlay))).catch(() => {});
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

  const toggleOverlay = async () => {
    setError(null);
    try {
      setOverlay((await invoke<Settings>("set_overlay", { enabled: !overlay })).overlay);
    } catch (e) {
      setError(String(e));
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
      <label className="switch" title="大亂鬥：混亂遊戲中顯示技能推薦和出裝分析；遊戲要開無邊框或視窗模式">
        <input type="checkbox" role="switch" className="toggle" checked={overlay} onChange={toggleOverlay} />
        <span>遊戲覆蓋層</span>
      </label>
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
