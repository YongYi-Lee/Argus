// 英雄統計：從 Python 版 stats.py 的 champion_table / item_table / augment_table / spell_table 移植，
// 另外加上每隻英雄的平均戰犯分數、戰犯和 MVP 次數。

import { blame, buildType, type Baseline, type BuildType } from "./blame";
import type { Match, Participant } from "./match";
import type { StaticData } from "./static";

/** 競技場、大亂鬥：混亂不顯示裝備勝率（沿用 Python 版的限制，依 Riot 政策只列次數）。 */
const NO_ITEM_WINRATE_QUEUES = new Set([1700, 1740, 1750]);
const NO_ITEM_WINRATE_MODES = new Set(["CHERRY", "KIWI", "KIWI_JADE"]);
export const itemWinrateAllowed = (m: Match) => !NO_ITEM_WINRATE_QUEUES.has(m.queueId) && !NO_ITEM_WINRATE_MODES.has(m.gameMode);

export interface MyGame {
  m: Match;
  p: Participant;
  score: number | null;
  tag: string;
  build: BuildType;
}

/** 每場挑出這個人，算好戰犯分數；重開、中止的不算。 */
export function myGames(matches: Match[], puuid: string, s: StaticData, bases?: Map<number, Baseline>): MyGame[] {
  const out: MyGame[] = [];
  for (const m of matches) {
    const p = m.participants.find((x) => x.puuid === puuid);
    if (!p || p.result === "remake" || p.result === "abort") continue;
    const r = blame(m, bases).find((x) => x.participantId === p.participantId);
    out.push({ m, p, score: r?.score ?? null, tag: r?.tag ?? "", build: buildType(p.items, s) });
  }
  return out;
}

export interface ChampRow {
  championId: number;
  games: number;
  wins: number;
  winrate: number;
  /** 競技場的平均名次；沒有名次的模式是 null */
  placement: number | null;
  k: number;
  d: number;
  a: number;
  kda: number;
  damage: number;
  kp: number;
  /** 平均戰犯分數（只算有評分的場次） */
  score: number | null;
  blamed: number;
  mvp: number;
}

const avg = (xs: number[]) => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : 0);

export function championTable(games: MyGame[]): ChampRow[] {
  const by = new Map<number, MyGame[]>();
  for (const g of games) by.set(g.p.championId, [...(by.get(g.p.championId) ?? []), g]);
  return [...by.entries()]
    .map(([championId, gs]) => {
      const ps = gs.map((g) => g.p);
      const scored = gs.filter((g) => g.score !== null).map((g) => g.score!);
      const placed = gs.filter((g) => g.m.isArena && g.p.placement > 0).map((g) => g.p.placement);
      const kills = ps.reduce((a, p) => a + p.kills, 0);
      const assists = ps.reduce((a, p) => a + p.assists, 0);
      const deaths = ps.reduce((a, p) => a + p.deaths, 0);
      const wins = ps.filter((p) => p.win).length;
      return {
        championId,
        games: gs.length,
        wins,
        winrate: wins / gs.length,
        placement: placed.length ? avg(placed) : null,
        k: kills / gs.length,
        d: deaths / gs.length,
        a: assists / gs.length,
        kda: (kills + assists) / Math.max(deaths, 1),
        damage: avg(ps.map((p) => p.damage)),
        kp: avg(ps.map((p) => p.killParticipation)),
        score: scored.length ? avg(scored) : null,
        blamed: gs.filter((g) => g.tag === "戰犯" || g.tag === "躺贏").length,
        mvp: gs.filter((g) => g.tag === "MVP" || g.tag === "盡力了").length,
      };
    })
    .sort((a, b) => b.games - a.games || b.winrate - a.winrate);
}

export interface CountRow<K> {
  key: K;
  games: number;
  /** 出現在幾成的場次 */
  rate: number;
  /** 依政策不能算勝率的是 null */
  winrate: number | null;
}

function countBy<K>(games: MyGame[], keysOf: (g: MyGame) => K[], keyStr: (k: K) => string, withWinrate: (g: MyGame) => boolean): CountRow<K>[] {
  const rows = new Map<string, { key: K; games: number; wins: number; rated: number }>();
  for (const g of games) {
    const seen = new Set<string>();
    for (const k of keysOf(g)) {
      const s = keyStr(k);
      if (seen.has(s)) continue;
      seen.add(s);
      const r = rows.get(s) ?? { key: k, games: 0, wins: 0, rated: 0 };
      r.games += 1;
      if (withWinrate(g)) {
        r.rated += 1;
        r.wins += g.p.win ? 1 : 0;
      }
      rows.set(s, r);
    }
  }
  return [...rows.values()]
    .map((r) => ({ key: r.key, games: r.games, rate: r.games / (games.length || 1), winrate: r.rated ? r.wins / r.rated : null }))
    .sort((a, b) => b.games - a.games || (b.winrate ?? 0) - (a.winrate ?? 0));
}

/** 成裝：最終裝備欄裡有這件的場次。競技場、大亂鬥：混亂只算次數。 */
export function itemTable(games: MyGame[], s: StaticData): CountRow<number>[] {
  const completed = (id: number) => {
    const it = s.items[id];
    const tags = new Set(it?.tags ?? []);
    return Boolean(it && !it.into && it.gold >= 900 && !tags.has("Consumable") && !tags.has("Trinket"));
  };
  return countBy(games, (g) => g.p.items.filter((id) => id && completed(id)), String, (g) => itemWinrateAllowed(g.m));
}

/** 強化：只列拿過幾次，不算勝率（依 Riot 政策）。 */
export function augmentTable(games: MyGame[]): CountRow<number>[] {
  return countBy(games, (g) => g.p.augments, String, () => false);
}

export function spellTable(games: MyGame[]): CountRow<number[]>[] {
  return countBy(games, (g) => [[...g.p.spells].filter(Boolean).sort((a, b) => a - b)], (k) => k.join("+"), () => true).filter((r) => r.key.length);
}

/** 打法（AP / AD / 坦 / 輔助）：跟裝備一樣，限制模式只算次數。 */
export function buildTable(games: MyGame[]): CountRow<BuildType>[] {
  return countBy(games, (g) => (g.build ? [g.build] : []), String, (g) => itemWinrateAllowed(g.m));
}
