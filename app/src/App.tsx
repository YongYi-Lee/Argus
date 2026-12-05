import { useEffect, useState } from "react";
import { action, invoke } from "./lib/perf";
import { api, type Status, type Summoner } from "./api";
import { setClientNames, type ClientNames } from "./lib/format";
import { loadStatic, type StaticData } from "./lib/static";
import { PlayerView } from "./components/PlayerView";
import { AutoAccept } from "./components/AutoAccept";
import { Updater } from "./components/Updater";
import { CurrentGame } from "./components/CurrentGame";
import { People, usePeople } from "./components/People";
import { Mayhem } from "./components/Mayhem";
import { Tft } from "./components/Tft";
import "./App.css";

type Page = "matches" | "champions" | "duo" | "met" | "mayhem" | "tft";
const PAGES: { key: Page; label: string }[] = [
  { key: "matches", label: "戰績" },
  { key: "champions", label: "英雄統計" },
  { key: "duo", label: "雙排" },
  { key: "met", label: "最近遇過" },
  { key: "mayhem", label: "大混亂出裝" },
  { key: "tft", label: "戰棋裝備" },
];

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

  const [page, setPage] = useState<Page>("matches");
  // 開過的頁面就留著不卸載，切回來不用重載、捲動位置也還在
  const [visited, setVisited] = useState<Set<Page>>(() => new Set(["matches"]));
  const go = (p: Page) => {
    action("page", { page: p });
    setPage(p);
    setVisited((v) => (v.has(p) ? v : new Set(v).add(p)));
  };

  // 大混亂對局裡我的英雄：自動切到大混亂出裝並選好那隻（n 讓同一隻再選一次也會觸發）
  const [mayhemFocus, setMayhemFocus] = useState<{ id: number; n: number } | null>(null);

  const people = usePeople(me?.puuid, visited.has("duo") || visited.has("met"));

  const open = (p: Summoner) => {
    setTabs((t) => (t.some((x) => x.puuid === p.puuid) ? t : [...t, { puuid: p.puuid, gameName: p.gameName, tagLine: p.tagLine }]));
    setActive(p.puuid);
    if (page !== "matches" && page !== "champions") go("matches");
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
  const playerPage = page === "matches" || page === "champions";

  return (
    <div className="layout">
      <aside className="side">
        <div className="brand">Argus</div>
        <nav>
          {PAGES.map((p) => (
            <button key={p.key} className={page === p.key ? "nav on" : "nav"} onClick={() => go(p.key)}>
              {p.label}
            </button>
          ))}
        </nav>
        <span className={status?.connected ? "dot on side-status" : "dot side-status"}>
          {status?.connected ? "已連線" : status ? "客戶端未開啟" : "檢查中…"}
        </span>
        <Updater />
      </aside>
    <main>
      <header className="row between">
        <h1>{PAGES.find((p) => p.key === page)?.label}</h1>
        <form className="row search" onSubmit={lookup}>
          <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder="查玩家：名字#標籤" />
          <button type="submit" disabled={!status?.connected || !query.includes("#")}>
            查詢
          </button>
        </form>
      </header>
      <AutoAccept />
      {s && (
        <CurrentGame
          s={s}
          me={me?.puuid}
          onOpen={open}
          onMayhemChampion={(id) => {
            setMayhemFocus({ id, n: Date.now() });
            go("mayhem");
          }}
        />
      )}
      {lookupError && <p className="error">{lookupError}</p>}
      {staticError && <p className="error">圖示資料載入失敗：{staticError}</p>}
      {!s && !staticError && <p className="sub">載入圖示資料中…</p>}

      <div hidden={!playerPage}>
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
        {/* 每個分頁各自留著，切換分頁不會重載已經載入的戰績 */}
        {s &&
          namesReady &&
          tabs.map((t) => (
            <div key={t.puuid} hidden={t.puuid !== active}>
              <PlayerView
                player={t}
                isMe={t.puuid === me?.puuid}
                s={s}
                connected={Boolean(status?.connected)}
                onOpen={open}
                view={page === "champions" ? "champions" : "matches"}
              />
            </div>
          ))}
      </div>

      {s &&
        (["duo", "met"] as const).map(
          (m) =>
            visited.has(m) && (
              <div key={m} hidden={page !== m}>
                <People mode={m} me={me?.puuid} s={s} onOpen={open} all={people.all} error={people.error} />
              </div>
            ),
        )}

      {s && visited.has("mayhem") && (
        <div hidden={page !== "mayhem"}>
          <Mayhem s={s} focus={mayhemFocus} />
        </div>
      )}

      {visited.has("tft") && (
        <div hidden={page !== "tft"}>
          <Tft />
        </div>
      )}
    </main>
    </div>
  );
}
