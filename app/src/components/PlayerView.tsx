import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, type Progress, type QueueCount, type Summoner } from "../api";
import { toMatch, type Match } from "../lib/match";
import { pct, queueName } from "../lib/format";
import type { StaticData } from "../lib/static";
import { MatchCard, type OpenPlayer } from "./MatchCard";
import type { Baseline } from "../lib/blame";
import { getBaselines, invalidateBaselines } from "../lib/baselineStore";
import { ChampionStats } from "./ChampionStats";

const PAGE = 30;

/** 同名的佇列（例如 1740、1750 都是競技場）合併成一個篩選選項。 */
function filterOptions(counts: QueueCount[]) {
  const map = new Map<string, { ids: number[]; count: number }>();
  for (const c of counts) {
    const name = queueName(c.queue_id, c.game_mode);
    const e = map.get(name) ?? { ids: [], count: 0 };
    e.ids.push(c.queue_id);
    e.count += c.count;
    map.set(name, e);
  }
  return [...map.entries()].map(([name, v]) => ({ name, ...v })).sort((a, b) => b.count - a.count);
}

/** 新抓到的對局疊在最上面：只取比目前最新一場還新、而且還沒有的。 */
export function prependNewer(old: Match[], latest: Match[]) {
  if (!old.length) return latest;
  const seen = new Set(old.map((m) => m.matchId));
  const fresh = latest.filter((m) => !seen.has(m.matchId) && m.creation >= old[0].creation);
  return fresh.length ? [...fresh, ...old] : old;
}

export type PlayerPage = "matches" | "champions";

export function PlayerView({ player, isMe, s, connected, onOpen, view }: {
  player: Summoner;
  isMe: boolean;
  s: StaticData;
  connected: boolean;
  onOpen: OpenPlayer;
  view: PlayerPage;
}) {
  const [counts, setCounts] = useState<QueueCount[]>([]);
  const [rec, setRec] = useState<{ games: number; wins: number } | null>(null);
  const [filter, setFilter] = useState("全部");
  const [matches, setMatches] = useState<Match[]>([]);
  const [done, setDone] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [bases, setBases] = useState<Map<number, Baseline> | undefined>();
  // 英雄統計開過一次就一直留著，切回來不用重算
  const [champsOpened, setChampsOpened] = useState(view === "champions");
  useEffect(() => {
    if (view === "champions") setChampsOpened(true);
  }, [view]);

  useEffect(() => {
    getBaselines(s).then(setBases).catch((e) => setError(`戰犯分析的基準資料載入失敗：${e}`));
  }, [s]);

  const options = useMemo(() => filterOptions(counts), [counts]);
  const total = counts.reduce((a, c) => a + c.count, 0);
  // 場數更新時 options 會重算，用內容當 key，篩選沒變就不會重載列表
  const queueKey = (options.find((o) => o.name === filter)?.ids ?? []).join(",");
  const queues = useMemo(() => (queueKey ? queueKey.split(",").map(Number) : []), [queueKey]);

  // 自動載入更多和背景更新都是非同步回呼，用 ref 拿最新的值。gen：換篩選就加一，舊的請求回來直接丟掉。
  const ref = useRef({ queues, gen: 0, count: 0, loading: false, done: false });
  ref.current.queues = queues;

  const loadMore = useCallback(async () => {
    const r = ref.current;
    if (r.loading || r.done) return;
    const gen = r.gen;
    r.loading = true;
    try {
      const rows = await api.listGames(player.puuid, r.queues, r.count, PAGE);
      if (gen !== r.gen) return;
      r.count += rows.length;
      r.done = rows.length < PAGE;
      setMatches((old) => [...old, ...rows.map(toMatch)]);
      setDone(r.done);
    } finally {
      if (gen === r.gen) r.loading = false;
    }
  }, [player.puuid]);

  const refresh = useCallback(async () => {
    setCounts(await api.queueCounts(player.puuid));
  }, [player.puuid]);

  useEffect(() => {
    refresh().catch((e) => setError(String(e)));
  }, [refresh]);

  useEffect(() => {
    api.record(player.puuid, queues).then(setRec).catch(() => {});
  }, [player.puuid, queues, total]);

  // 換人或換篩選才從頭載
  useEffect(() => {
    const r = ref.current;
    r.gen += 1;
    r.count = 0;
    r.done = false;
    r.loading = false;
    setMatches([]);
    setDone(false);
    loadMore().catch((e) => setError(String(e)));
  }, [player.puuid, queues, loadMore]);

  // 有新對局（手動更新或對局結束自動更新）：疊在最上面，已經載入的不動
  const loadNewer = useCallback(async () => {
    const r = ref.current;
    if (!r.count) {
      // 原本是空的（第一次匯入）：當作從頭載
      r.done = false;
      return loadMore();
    }
    const gen = r.gen;
    const rows = await api.listGames(player.puuid, r.queues, 0, PAGE);
    if (gen !== r.gen) return;
    setMatches((old) => {
      const next = prependNewer(old, rows.map(toMatch));
      r.count = next.length;
      return next;
    });
  }, [player.puuid, loadMore]);

  useEffect(() => {
    const off = api.onProgress((p) => {
      if (p.puuid !== player.puuid) return;
      setProgress(p);
      if (p.done && p.added > 0) {
        invalidateBaselines();
        getBaselines(s).then(setBases).catch(() => {});
        refresh().catch(() => {});
        loadNewer().catch((e) => setError(String(e)));
      }
    });
    return () => void off.then((f) => f());
  }, [player.puuid, s, refresh, loadNewer]);

  // 捲到底自動載入下一頁
  const sentinel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = sentinel.current;
    if (!el) return;
    const io = new IntersectionObserver((es) => es[0].isIntersecting && loadMore().catch((e) => setError(String(e))), {
      rootMargin: "800px",
    });
    io.observe(el);
    return () => io.disconnect();
  }, [loadMore, view, matches.length > 0]);

  const runImport = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.importHistory(isMe ? undefined : player.puuid);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section>
      <div className="profile row between">
        <div>
          <h2>
            {player.gameName}
            <span className="tag">#{player.tagLine}</span>
            {isMe && <span className="me">我</span>}
          </h2>
          <p className="sub">
            本機 {total.toLocaleString()} 場
            {rec && rec.games > 0 && (
              <>
                {filter !== "全部" && `　${filter} ${rec.games.toLocaleString()} 場`}
                {`　勝率 ${pct(rec.wins / rec.games)}（${rec.wins} 勝 ${rec.games - rec.wins} 敗）`}
              </>
            )}
          </p>
        </div>
        <div className="row">
          <select value={filter} onChange={(e) => setFilter(e.target.value)}>
            <option value="全部">全部（{total}）</option>
            {options.map((o) => (
              <option key={o.name} value={o.name}>
                {o.name}（{o.count}）
              </option>
            ))}
          </select>
          <button onClick={runImport} disabled={busy || !connected} title={connected ? "" : "要先開英雄聯盟客戶端"}>
            {busy ? `匯入中 ${progress?.fetched ?? 0} 場…` : "從 SGP 更新"}
          </button>
        </div>
      </div>
      {progress && !progress.done && !busy && <p className="sub">正在更新戰績：已抓 {progress.fetched} 場…</p>}
      {progress?.done && <p className="sub">上次更新：抓 {progress.fetched} 場，新增 {progress.added} 場</p>}
      {error && <p className="error">{error}</p>}
      {total === 0 && !busy && <p className="sub">本機還沒有這個人的對局，按「從 SGP 更新」抓最近 1000 場。</p>}

      {champsOpened && bases && (
        <div hidden={view !== "champions"}>
          <ChampionStats puuid={player.puuid} queues={queues} s={s} bases={bases} version={total} />
        </div>
      )}
      {view === "champions" && !bases && <p className="sub">載入戰犯基準資料中…</p>}
      <div hidden={view !== "matches"}>
        <div className="matches">
          {matches.map((m) => (
            <MatchCard key={m.matchId} m={m} s={s} me={player.puuid} onOpen={onOpen} bases={bases} />
          ))}
        </div>
        {!done && matches.length > 0 && (
          <div ref={sentinel}>
            <button className="more-btn" onClick={() => loadMore().catch((e) => setError(String(e)))}>
              載入更多
            </button>
          </div>
        )}
        {done && matches.length > PAGE && <p className="sub end-note">已經顯示全部 {matches.length} 場</p>}
      </div>
    </section>
  );
}
