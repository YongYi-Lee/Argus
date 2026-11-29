import { Fragment, useEffect, useMemo, useState } from "react";
import { invoke, measure } from "../lib/perf";
import { toMatch, type Match, type RawGame } from "../lib/match";
import type { Baseline } from "../lib/blame";
import {
  augmentTable,
  buildTable,
  championTable,
  itemTable,
  myGames,
  spellTable,
  type ChampRow,
  type CountRow,
  type MyGame,
} from "../lib/champStats";
import { augmentName, champName, itemName, spellName, type StaticData } from "../lib/static";
import { pct } from "../lib/format";
import { Augment, Champ, Item, Spell } from "./Icons";

type SortKey = "games" | "winrate" | "kda" | "damage" | "kp" | "score" | "blamed" | "placement";
const COLS: { key: SortKey; label: string; title?: string }[] = [
  { key: "games", label: "場數" },
  { key: "winrate", label: "勝率" },
  { key: "placement", label: "平均名次", title: "只有競技場有" },
  { key: "kda", label: "KDA" },
  { key: "damage", label: "傷害" },
  { key: "kp", label: "參團率" },
  { key: "score", label: "平均評分", title: "戰犯分析的分數，隊伍平均 = 100" },
  { key: "blamed", label: "戰犯", title: "被標成戰犯（輸）或躺贏（贏）的場數" },
];

function CountList<K>({ rows, render, label, limit = 8 }: { rows: CountRow<K>[]; render: (k: K) => React.ReactNode; label: string; limit?: number }) {
  if (!rows.length) return null;
  const anyWinrate = rows.some((r) => r.winrate !== null);
  return (
    <div className="count-list">
      <h4>{label}</h4>
      {rows.slice(0, limit).map((r, i) => (
        <div key={i} className="count-row">
          {render(r.key)}
          <span className="num">{r.games} 場</span>
          <span className="num sub">{pct(r.rate)}</span>
          {anyWinrate && <span className="num">{r.winrate === null ? "—" : pct(r.winrate)}</span>}
        </div>
      ))}
    </div>
  );
}

function Detail({ games, s }: { games: MyGame[]; s: StaticData }) {
  const items = itemTable(games, s);
  const anyRestricted = items.some((r) => r.winrate === null) || games.some((g) => g.p.augments.length);
  return (
    <div className="champ-detail">
      <CountList label="成裝（場數 · 出場率 · 勝率）" rows={items} render={(id) => (<><Item s={s} id={id} size={22} /><span>{itemName(s, id)}</span></>)} />
      <CountList label="打法" rows={buildTable(games)} render={(b) => <span>{b}</span>} limit={4} />
      <CountList label="召喚師技能" rows={spellTable(games)} limit={4}
        render={(ids) => (<>{ids.map((id) => <Spell key={id} s={s} id={id} size={20} />)}<span>{ids.map((id) => spellName(s, id)).join(" + ")}</span></>)} />
      <CountList label="常拿的強化（只列次數）" rows={augmentTable(games)} limit={10}
        render={(id) => (<><Augment s={s} id={id} size={20} /><span>{augmentName(s, id)}</span></>)} />
      {anyRestricted && <p className="sub small-note">競技場、大亂鬥：混亂的裝備和強化依 Riot 政策只列次數，不算勝率。</p>}
    </div>
  );
}

/** `version`：本機場數，有新對局時變動，讓統計重算。 */
export function ChampionStats({ puuid, queues, s, bases, version }: {
  puuid: string;
  queues: number[];
  s: StaticData;
  bases?: Map<number, Baseline>;
  version?: number;
}) {
  // 全部模式只抓一次留著；換篩選只在記憶體裡過濾。戰犯基準晚到只重算分數，不重抓對局。
  const [raw, setRaw] = useState<Match[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sort, setSort] = useState<SortKey>("games");
  const [asc, setAsc] = useState(false); // 再點一次同一欄：反過來排
  const [open, setOpen] = useState<number | null>(null);

  useEffect(() => {
    setRaw(null);
  }, [puuid]);

  // 有新對局時在背景重抓，抓好前畫面先留著舊的
  useEffect(() => {
    let stale = false;
    invoke<RawGame[]>("compact_games", { puuid, queues: [] })
      .then((rows) => !stale && (setRaw(rows.map(toMatch)), setError(null)))
      .catch((e) => !stale && setError(String(e)));
    return () => {
      stale = true;
    };
  }, [puuid, version]);

  const all = useMemo<MyGame[] | null>(
    () => (raw ? measure("myGames", () => myGames(raw, puuid, s, bases), { games: raw.length }) : null),
    [raw, puuid, s, bases],
  );

  const games = useMemo(() => {
    if (!all || !queues.length) return all;
    const want = new Set(queues);
    return all.filter((g) => want.has(g.m.queueId));
  }, [all, queues]);

  const rows = useMemo(() => {
    const t = games ? championTable(games) : [];
    // 名次越小越好，取負號讓「預設」一樣是好的在上面；沒資料的（null）不管正反都排最後
    const v = (r: ChampRow) => (sort === "placement" ? (r.placement === null ? null : -r.placement) : r[sort]);
    const dir = asc ? -1 : 1;
    return [...t].sort((a, b) => {
      const x = v(a);
      const y = v(b);
      if (x === null || y === null) return (x === null ? 1 : 0) - (y === null ? 1 : 0) || b.games - a.games;
      return dir * (y - x) || b.games - a.games;
    });
  }, [games, sort, asc]);

  const sortBy = (k: SortKey) => {
    if (k === sort) setAsc(!asc);
    else (setSort(k), setAsc(false));
  };

  if (error) return <p className="error">{error}</p>;
  if (!games) return <p className="sub">計算中…</p>;
  if (!games.length) return <p className="sub">這個篩選沒有對局。</p>;

  const wins = games.filter((g) => g.p.win).length;
  const scored = games.filter((g) => g.score !== null);
  const showPlacement = rows.some((r) => r.placement !== null);
  const cols = COLS.filter((c) => c.key !== "placement" || showPlacement);

  return (
    <div className="champ-stats">
      <div className="row stat-row">
        <div className="stat"><span className="label">場數</span><b>{games.length}</b></div>
        <div className="stat"><span className="label">勝率</span><b>{pct(wins / games.length)}</b></div>
        <div className="stat"><span className="label">英雄數</span><b>{rows.length}</b></div>
        {scored.length > 0 && (
          <div className="stat">
            <span className="label">平均評分</span>
            <b>{Math.round(scored.reduce((a, g) => a + g.score!, 0) / scored.length)}</b>
          </div>
        )}
        <div className="stat"><span className="label">戰犯 / 躺贏</span><b>{games.filter((g) => g.tag === "戰犯" || g.tag === "躺贏").length}</b></div>
      </div>

      <table className="champ-table">
        <thead>
          <tr>
            <th className="num rank">#</th>
            <th>英雄</th>
            {cols.map((c) => (
              <th
                key={c.key}
                className={sort === c.key ? (asc ? "num sorted asc" : "num sorted") : "num"}
                title={c.title ?? "點一下排序，再點一下反過來"}
                onClick={() => sortBy(c.key)}
              >
                {c.label}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((r, i) => (
            <Fragment key={r.championId}>
              <tr className={open === r.championId ? "open" : ""} onClick={() => setOpen(open === r.championId ? null : r.championId)}>
                <td className="num rank sub">{i + 1}</td>
                <td>
                  <div className="who">
                    <Champ s={s} id={r.championId} size={28} />
                    {champName(s, r.championId)}
                  </div>
                </td>
                <td className="num">{r.games}</td>
                <td className={r.winrate >= 0.55 ? "num win-text" : r.winrate < 0.45 ? "num loss-text" : "num"}>{pct(r.winrate)}</td>
                {showPlacement && <td className="num">{r.placement?.toFixed(1) ?? "—"}</td>}
                <td className="num">
                  {r.kda.toFixed(2)}
                  <div className="sub">{r.k.toFixed(1)}/{r.d.toFixed(1)}/{r.a.toFixed(1)}</div>
                </td>
                <td className="num">{Math.round(r.damage).toLocaleString()}</td>
                <td className="num">{pct(r.kp)}</td>
                <td className="num">{r.score === null ? "—" : Math.round(r.score)}</td>
                <td className="num">{r.blamed || ""}</td>
              </tr>
              {open === r.championId && (
                <tr className="detail-row">
                  <td colSpan={cols.length + 2}>
                    <Detail games={games.filter((g) => g.p.championId === r.championId)} s={s} />
                  </td>
                </tr>
              )}
            </Fragment>
          ))}
        </tbody>
      </table>
    </div>
  );
}
