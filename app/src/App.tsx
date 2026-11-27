import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { api, type Status, type Summoner } from "./api";
import { setClientNames, type ClientNames } from "./lib/format";
import { loadStatic, type StaticData } from "./lib/static";
import { PlayerView } from "./components/PlayerView";
import { AutoAccept } from "./components/AutoAccept";
import { CurrentGame } from "./components/CurrentGame";
import "./App.css";

export default function App() {
  const [status, setStatus] = useState<Status | null>(null);
  const [s, setS] = useState<StaticData | null>(null);
  const [staticError, setStaticError] = useState<string | null>(null);
  const [tabs, setTabs] = useState<Summoner[]>([]);
  const [active, setActive] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [lookupError, setLookupError] = useState<string | null>(null);

  // 官方名稱要在畫面算佇列名稱前載好；失敗（沒連線也沒存檔）就用內建名稱
  const [namesReady, setNamesReady] = useState(false);
  useEffect(() => {
    invoke<ClientNames>("client_names")
      .then(setClientNames)
      .catch(() => {})
      .finally(() => setNamesReady(true));
  }, [status?.connected]);

  useEffect(() => {
    loadStatic().then(setS).catch((e) => setStaticError(String(e)));
    const tick = () => api.status().then(setStatus).catch(() => {});
    tick();
    const id = setInterval(tick, 5000);
    return () => clearInterval(id);
  }, []);

  // 連上客戶端後，把自己放在第一個分頁。記住上次登入的帳號，客戶端沒開也能看本機戰績。
  const [lastMe] = useState<Summoner | null>(() => {
    try {
      return JSON.parse(localStorage.getItem("me") ?? "null");
    } catch {
      return null;
    }
  });
  const me = status?.me ?? lastMe;
  useEffect(() => {
    if (!me) return;
    try {
      localStorage.setItem("me", JSON.stringify(me));
    } catch {
      /* 存不了就算了 */
    }
    setTabs((t) => (t.some((x) => x.puuid === me.puuid) ? t : [me, ...t]));
    setActive((a) => a ?? me.puuid);
  }, [me]);

  const open = (p: Summoner) => {
    setTabs((t) => (t.some((x) => x.puuid === p.puuid) ? t : [...t, { puuid: p.puuid, gameName: p.gameName, tagLine: p.tagLine }]));
    setActive(p.puuid);
    window.scrollTo({ top: 0 });
  };

  const close = (puuid: string) => {
    setTabs((t) => t.filter((x) => x.puuid !== puuid));
    if (active === puuid) setActive(me?.puuid ?? null);
  };

  const lookup = async (e: React.FormEvent) => {
    e.preventDefault();
    setLookupError(null);
    try {
      open(await api.lookupPlayer(query));
      setQuery("");
    } catch (err) {
      setLookupError(String(err));
    }
  };

  const current = tabs.find((t) => t.puuid === active);

  return (
    <main>
      <header className="row between">
        <h1>LoL 戰績</h1>
        <form className="row search" onSubmit={lookup}>
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="查玩家：名字#標籤" />
          <button type="submit" disabled={!status?.connected || !query.includes("#")}>
            查詢
          </button>
          <span className={status?.connected ? "dot on" : "dot"}>
            {status?.connected ? "已連線" : status ? "客戶端未開啟" : "檢查中…"}
          </span>
        </form>
      </header>
      <AutoAccept />
      {s && <CurrentGame s={s} me={me?.puuid} onOpen={open} />}
      {lookupError && <p className="error">{lookupError}</p>}
      {staticError && <p className="error">圖示資料載入失敗：{staticError}</p>}

      {tabs.length > 0 && (
        <nav className="tabs">
          {tabs.map((t) => (
            <span key={t.puuid} className={t.puuid === active ? "tab active" : "tab"}>
              <button className="link" onClick={() => setActive(t.puuid)}>
                {t.puuid === me?.puuid && <b className="me">我</b>} {t.gameName}
              </button>
              {t.puuid !== me?.puuid && (
                <button className="link x" onClick={() => close(t.puuid)} aria-label="關閉">
                  ×
                </button>
              )}
            </span>
          ))}
        </nav>
      )}

      {!current && status && !status.connected && <p className="sub">{status.error}　開啟英雄聯盟客戶端後會自動連線。</p>}
      {current && s && namesReady && (
        <PlayerView
          key={`${current.puuid}-${status?.connected ? 1 : 0}`}
          player={current}
          isMe={current.puuid === me?.puuid}
          s={s}
          connected={Boolean(status?.connected)}
          onOpen={open}
        />
      )}
      {current && !s && !staticError && <p className="sub">載入圖示資料中…</p>}
    </main>
  );
}
