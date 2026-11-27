// 單場分析：時間軸（SGP 的 DETAILS）算出經濟曲線、出裝順序、重要事件。
// 從 Python 版 stats.py 的 gold_curve / player_curve / key_events / build_order / full_stats 移植。

import type { Match, RawGame } from "./match";
import { champName, type StaticData } from "./static";

const n = (v: unknown) => (typeof v === "number" ? v : 0);
const frames = (tl: RawGame): RawGame[] => (Array.isArray(tl?.frames) ? tl.frames : []);

export const CURVES = { totalGold: "經濟", level: "等級", xp: "經驗", minionsKilled: "小兵" } as const;
export type CurveMetric = keyof typeof CURVES;

export interface TeamPoint {
  minute: number;
  blue: number;
  red: number;
  /** 藍 - 紅 */
  diff: number;
}

/** 每分鐘雙方的總和與差距（藍 - 紅）。競技場沒有兩隊，回傳空陣列。 */
export function teamCurve(m: Match, tl: RawGame, metric: CurveMetric = "totalGold"): TeamPoint[] {
  if (m.isArena) return [];
  const team = new Map(m.participants.map((p) => [p.participantId, p.teamId]));
  return frames(tl).map((fr) => {
    let blue = 0;
    let red = 0;
    for (const [pid, pf] of Object.entries<RawGame>(fr.participantFrames ?? {})) {
      const v = metric === "minionsKilled" ? n(pf.minionsKilled) + n(pf.jungleMinionsKilled) : n(pf[metric]);
      if (team.get(Number(pid)) === 100) blue += v;
      else red += v;
    }
    return { minute: n(fr.timestamp) / 60000, blue, red, diff: blue - red };
  });
}

export interface BuildStep {
  minute: number;
  itemId: number;
}

/** 購買順序：只列合成完的裝備，按「撤銷」的會扣掉。 */
export function buildOrder(tl: RawGame, participantId: number, s: StaticData): BuildStep[] {
  const completed = (id: number) => {
    const it = s.items[id];
    const tags = new Set(it?.tags ?? []);
    return Boolean(it && !it.into && it.gold >= 900 && !tags.has("Consumable") && !tags.has("Trinket"));
  };
  const out: BuildStep[] = [];
  for (const fr of frames(tl))
    for (const e of fr.events ?? []) {
      if (n(e.participantId) !== participantId) continue;
      if (e.type === "ITEM_PURCHASED" && completed(n(e.itemId))) out.push({ minute: n(e.timestamp) / 60000, itemId: n(e.itemId) });
      else if (e.type === "ITEM_UNDO" && out.length && out[out.length - 1].itemId === n(e.beforeId)) out.pop();
    }
  return out;
}

export type EventKind = "擊殺" | "野怪" | "建築";
export interface GameEvent {
  minute: number;
  /** 拿到這個事件的隊伍：100 藍、200 紅，不知道是 0 */
  team: number;
  kind: EventKind;
  text: string;
  /** 擊殺的話，連殺數（雙殺以上會標出來） */
  multi?: number;
}

const MONSTERS: Record<string, string> = { DRAGON: "小龍", BARON_NASHOR: "巴龍", RIFTHERALD: "預示者", HORDE: "虛空幼蟲", ATAKHAN: "阿塔坎" };
const BUILDINGS: Record<string, string> = { TOWER_BUILDING: "防禦塔", INHIBITOR_BUILDING: "兵營" };
const LANES: Record<string, string> = { TOP_LANE: "上路", MID_LANE: "中路", BOT_LANE: "下路" };

export function keyEvents(m: Match, tl: RawGame, s: StaticData): GameEvent[] {
  const champ = new Map(m.participants.map((p) => [p.participantId, champName(s, p.championId)]));
  const team = new Map(m.participants.map((p) => [p.participantId, p.teamId]));
  const out: GameEvent[] = [];
  for (const fr of frames(tl))
    for (const e of fr.events ?? []) {
      const minute = n(e.timestamp) / 60000;
      if (e.type === "CHAMPION_KILL") {
        const killer = n(e.killerId);
        const t = team.get(killer) ?? (300 - (team.get(n(e.victimId)) ?? 100));
        out.push({ minute, team: t, kind: "擊殺", text: `${champ.get(killer) ?? "小兵 / 塔"} → ${champ.get(n(e.victimId)) ?? "?"}` });
      } else if (e.type === "CHAMPION_SPECIAL_KILL" && e.killType === "KILL_MULTI") {
        // 多殺會另外發一個事件，把它標在最近的那次擊殺上
        const last = [...out].reverse().find((x) => x.kind === "擊殺" && x.team === team.get(n(e.killerId)));
        if (last) last.multi = n(e.multiKillLength);
      } else if (e.type === "ELITE_MONSTER_KILL") {
        const sub = e.monsterSubType ? `（${String(e.monsterSubType).replace(/_DRAGON$/, "")}）` : "";
        out.push({ minute, team: n(e.killerTeamId), kind: "野怪", text: `${MONSTERS[e.monsterType] ?? e.monsterType ?? ""}${sub}` });
      } else if (e.type === "BUILDING_KILL") {
        // teamId 是被摧毀建築的那一方
        out.push({ minute, team: 300 - n(e.teamId), kind: "建築", text: `${LANES[e.laneType] ?? ""}${BUILDINGS[e.buildingType] ?? e.buildingType ?? ""}` });
      }
    }
  return out;
}

// ---------------------------------------------------------------- 完整數據（10 人的所有數值）
export const LABELS: Record<string, string> = {
  kills: "擊殺", deaths: "死亡", assists: "助攻", champLevel: "等級",
  totalDamageDealtToChampions: "對英雄傷害", physicalDamageDealtToChampions: "對英雄物理傷害",
  magicDamageDealtToChampions: "對英雄魔法傷害", trueDamageDealtToChampions: "對英雄真實傷害",
  totalDamageDealt: "總傷害", physicalDamageDealt: "物理傷害", magicDamageDealt: "魔法傷害",
  trueDamageDealt: "真實傷害", largestCriticalStrike: "最大爆擊",
  totalDamageTaken: "承受傷害", physicalDamageTaken: "承受物理傷害", magicDamageTaken: "承受魔法傷害",
  trueDamageTaken: "承受真實傷害", damageSelfMitigated: "自身減免傷害",
  totalHeal: "治療量", totalHealsOnTeammates: "治療隊友", totalUnitsHealed: "治療單位數",
  totalDamageShieldedOnTeammates: "隊友護盾量",
  timeCCingOthers: "控場分數", totalTimeCCDealt: "控場總時間",
  goldEarned: "獲得金錢", goldSpent: "花費金錢",
  totalMinionsKilled: "小兵", neutralMinionsKilled: "野怪",
  visionScore: "視野分數", wardsPlaced: "插眼", wardsKilled: "拆眼", visionWardsBoughtInGame: "買真眼",
  largestKillingSpree: "最大連殺", killingSprees: "連殺次數", largestMultiKill: "最大多殺",
  doubleKills: "雙殺", tripleKills: "三殺", quadraKills: "四殺", pentaKills: "五殺",
  firstBloodKill: "首殺", firstBloodAssist: "首殺助攻", firstTowerKill: "首塔",
  turretKills: "推塔", inhibitorKills: "推兵營", damageDealtToTurrets: "對塔傷害",
  damageDealtToObjectives: "對目標傷害", damageDealtToBuildings: "對建築傷害",
  longestTimeSpentLiving: "最長存活（秒）", totalTimeSpentDead: "死亡總時間（秒）",
  spell1Casts: "Q 施放", spell2Casts: "W 施放", spell3Casts: "E 施放", spell4Casts: "R 施放",
  summoner1Casts: "召喚師技能 1 次數", summoner2Casts: "召喚師技能 2 次數",
};
const SKIP = ["item", "perk", "statPerk", "playerAugment", "summoner1Id", "summoner2Id", "spell1Id", "spell2Id", "participantId",
  "teamId", "championId", "profileIcon", "playerSubteamId", "subteamPlacement", "placement", "playerScore", "PlayerScore",
  "summonerLevel", "champExperience", "win"];

/** 每一列是一個數據項目，值依參賽者順序。有中文名稱的排前面。 */
export function fullStats(m: Match): { key: string; label: string; values: number[] }[] {
  const keys: string[] = [];
  for (const p of m.participants)
    for (const [k, v] of Object.entries(p.raw))
      if (!keys.includes(k) && !SKIP.some((x) => k.startsWith(x)) && (typeof v === "number" || typeof v === "boolean")) keys.push(k);
  const order = Object.keys(LABELS);
  keys.sort((a, b) => {
    const ia = order.indexOf(a);
    const ib = order.indexOf(b);
    if (ia >= 0 && ib >= 0) return ia - ib;
    if (ia >= 0 || ib >= 0) return ia >= 0 ? -1 : 1;
    return a.localeCompare(b);
  });
  return keys.map((k) => ({ key: k, label: LABELS[k] ?? k, values: m.participants.map((p) => Number(p.raw[k] ?? 0)) }));
}
