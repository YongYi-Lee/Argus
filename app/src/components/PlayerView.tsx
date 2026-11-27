import { useCallback, useEffect, useMemo, useState } from "react";
import { api, type Progress, type QueueCount, type Summoner } from "../api";
import { toMatch, type Match } from "../lib/match";
import { queueName } from "../lib/format";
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

export function PlayerView({ player, isMe, s, connected, onOpen }: {
  player: Summoner;
  isMe: boolean;
  s: StaticData;
  connected: boolean;
  onOpen: OpenPlayer;
}) {
  const [counts, setCounts] = useState<QueueCount[]>([]);
  const [filter, setFilter] = useState("全部");
  const [matches, setMatches] = useState<Match[]>([]);
  const [done, setDone] = useState(false);
  const [progress, setProgress] = useState<Progress | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [bases, setBases] = useState<Map<number, Baseline> | undefined>();
  const [view, setView] = useState<"matches" | "champions">("matches");

  useEffect(() => {
    getBaselines(s).then(setBases).catch((e) => setError(`戰犯分析的基準資料載入失敗：${e}`));
  }, [s]);

  const options = useMemo(() => filterOptions(counts), [counts]);
  const total = counts.reduce((a, c) => a + c.count, 0);
  const queues = useMemo(() => options.find((o) => o.name === filter)?.ids ?? [], [options, filter]);

  const load = useCallback(
    async (reset: boolean) => {
      const offset = reset ? 0 : matches.length;
      const rows = await api.listGames(player.puuid, queues, offset, PAGE);
      const next = rows.map(toMatch);
      setMatches((old) => (reset ? next : [...old, ...next]));
      setDone(rows.length < PAGE);
    },
    [player.puuid, queues, matches.length],
  );

  const refresh = useCallback(async () => {
    setCounts(await api.queueCounts(player.puuid));
  }, [player.puuid]);

  useEffect(() => {
    refresh().catch((e) => setError(String(e)));
  }, [refresh]);

  useEffect(() => {
    load(true).catch((e) => setError(String(e)));
    // 只在換人或換篩選時重載
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [player.puuid, queues]);

  useEffect(() => {
    const off = api.onProgress((p) => p.puuid === player.puuid && setProgress(p));
    return () => void off.then((f) => f());
  }, [player.puuid]);

  const runImport = async () => {
    setBusy(true);
    setError(null);
    try {
      await api.importHistory(isMe ? undefined : player.puuid);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
      invalidateBaselines();
      getBaselines(s).then(setBases).catch(() => {});
      await refresh();
      await load(true);
    }
  };

  const wins = matches.filter((m) => m.participants.find((p) => p.puuid === player.puuid)?.win).length;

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
            {matches.length > 0 && `　已載入 ${matches.length} 場勝率 ${Math.round((wins / matches.length) * 100)}%`}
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
      {progress?.done && !busy && (
        <p className="sub">上次更新：抓 {progress.fetched} 場，新增 {progress.added} 場</p>
      )}
      {error && <p className="error">{error}</p>}
      {total === 0 && !busy && <p className="sub">本機還沒有這個人的對局，按「從 SGP 更新」抓最近 1000 場。</p>}

      {total > 0 && (
        <div className="seg">
          <button className={view === "matches" ? "on" : ""} onClick={() => setView("matches")}>
            戰績
          </button>
          <button className={view === "champions" ? "on" : ""} onClick={() => setView("champions")}>
            英雄統計
          </button>
        </div>
      )}

      {view === "champions" ? (
        bases && <ChampionStats puuid={player.puuid} queues={queues} s={s} bases={bases} />
      ) : (
        <>
          <div className="matches">
            {matches.map((m) => (
              <MatchCard key={m.matchId} m={m} s={s} me={player.puuid} onOpen={onOpen} bases={bases} />
            ))}
          </div>
          {!done && matches.length > 0 && (
            <button className="more-btn" onClick={() => load(false)}>
              載入更多
            </button>
          )}
        </>
      )}
    </section>
  );
}
