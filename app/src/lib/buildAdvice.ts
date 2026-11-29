// 即時出裝分析：底子用 OP.GG 的核心裝，再看這場敵方陣容用規則調整。
// 門檻和裝備清單都是經驗規則，沒有統計驗證，實際打幾場再調。
// 大亂鬥：混亂不顯示勝率（Riot 不允許），核心裝用場數挑。
import type { MayhemBuild } from "../api";
import type { LivePlayer } from "./live";
import type { StaticData } from "./static";

/** 會自己回血的英雄（Data Dragon id），看到就考慮重傷。 */
const HEALERS = new Set([
  "Aatrox", "Soraka", "Vladimir", "Sylas", "Swain", "DrMundo", "Warwick", "Yuumi", "Sona", "Nami",
  "Briar", "Illaoi", "Fiddlesticks", "Maokai", "Volibear", "Olaf", "Kayn", "Nasus", "Seraphine", "Milio",
]);

type Kind = "ad" | "ap" | "tank";

/** 每類的候選裝備（優先順序由前到後），找不到或地圖上買不到的會跳過。 */
const CANDIDATES: Record<string, Record<Kind, number[]>> = {
  antiheal: { ad: [3033, 6609, 3123], ap: [3165, 3916], tank: [3075, 3076] },
  armorPen: { ad: [3036, 6694, 3071], ap: [], tank: [] },
  magicPen: { ad: [], ap: [3135, 3137], tank: [] },
  armor: { ad: [6333, 3026], ap: [3157], tank: [3143, 3075, 3110] },
  mr: { ad: [3156, 3139], ap: [3102], tank: [4401, 3065] },
};
const STEELCAPS = 3047;
const MERCURY = 3111;

/** 門檻：敵方某類傷害占比超過這個就建議對應防裝。 */
export const DAMAGE_SHARE = 0.65;
/** 一件完整裝備大約的價格，用來把「誰比較肥」換成權重。 */
const FED_GOLD = 3000;

export interface Tip {
  id: number;
  why: string;
}

export interface Advice {
  /** 敵方傷害裡物理的比例（0–1）。 */
  physical: number;
  next: Tip | null;
  tips: Tip[];
}

const gold = (s: StaticData, ids: number[]) => ids.reduce((n, id) => n + (s.items[id]?.gold ?? 0), 0);

/** 這個人的傷害有多少比例是物理：英雄本身的評分當底，有裝備之後主要看裝備。 */
export function physicalRatio(s: StaticData, p: LivePlayer): number {
  const c = s.champions[p.champ];
  const prior = c && (c.attack ?? 0) + (c.magic ?? 0) > 0 ? (c.attack ?? 0) / ((c.attack ?? 0) + (c.magic ?? 0)) : 0.5;
  let ad = 0, ap = 0;
  for (const id of p.items) {
    const it = s.items[id];
    if (!it) continue;
    if ((it.ad ?? 0) > 0) ad += it.gold;
    if ((it.ap ?? 0) > 0) ap += it.gold;
  }
  return ad + ap > 0 ? 0.3 * prior + 0.7 * (ad / (ad + ap)) : prior;
}

export function myKind(s: StaticData, p: LivePlayer): Kind {
  const c = s.champions[p.champ];
  if (c?.tags[0] === "Tank") return "tank";
  return physicalRatio(s, p) >= 0.5 ? "ad" : "ap";
}

/** 從候選裡挑一件：優先這隻英雄在 OP.GG 出過的，其次清單順序；要咆嘯深淵買得到。 */
function pick(s: StaticData, ids: number[], seen: Set<number>): number | null {
  const ok = ids.filter((id) => s.items[id] && s.items[id].aram !== false);
  return ok.find((id) => seen.has(id)) ?? ok[0] ?? null;
}

export function advise(s: StaticData, me: LivePlayer, enemies: LivePlayer[], build: MayhemBuild | null): Advice {
  const own = new Set(me.items);
  const kind = myKind(s, me);
  const opggItems = new Set([...(build?.coreBuilds ?? []), ...(build?.boots ?? [])].flatMap((r) => r.ids));
  const name = (p: LivePlayer) => s.champions[p.champ]?.name ?? "?";

  // 敵方傷害組成：肥的人權重高，坦克打得比較痛的少
  let phys = 0, total = 0;
  for (const e of enemies) {
    const tank = s.champions[e.champ]?.tags[0] === "Tank";
    const w = (1 + gold(s, e.items) / FED_GOLD) * (tank ? 0.6 : 1);
    phys += w * physicalRatio(s, e);
    total += w;
  }
  const physical = total > 0 ? phys / total : 0.5;

  const tips: Tip[] = [];
  const add = (cat: string, why: string) => {
    const list = CANDIDATES[cat][kind];
    if (list.some((id) => own.has(id))) return;
    const id = pick(s, list, opggItems);
    if (id) tips.push({ id, why });
  };

  // 鞋子：還沒有進階鞋時
  const hasBoots = me.items.some((id) => id !== 1001 && s.items[id]?.tags.includes("Boots"));
  if (!hasBoots) {
    const share = Math.round(Math.max(physical, 1 - physical) * 100);
    if (physical >= DAMAGE_SHARE) tips.push({ id: STEELCAPS, why: `敵方傷害約 ${share}% 是物理` });
    else if (1 - physical >= DAMAGE_SHARE) tips.push({ id: MERCURY, why: `敵方傷害約 ${share}% 是魔法` });
  }

  // 重傷：回血英雄算 1，每件吸血 / 全能吸血的完整裝算 0.5
  const healers = enemies.filter((e) => HEALERS.has(s.champions[e.champ]?.id ?? ""));
  const vamp = enemies.flatMap((e) => e.items).filter((id) => {
    const it = s.items[id];
    return it && it.gold >= 2000 && (it.tags.includes("LifeSteal") || it.tags.includes("SpellVamp"));
  }).length;
  if (healers.length + vamp * 0.5 >= 1.5) {
    const who = healers.map(name).join("、");
    add("antiheal", who ? `敵方有回血：${who}${vamp ? ` 和 ${vamp} 件吸血裝` : ""}` : `敵方有 ${vamp} 件吸血裝`);
  }

  // 防裝：只有已經在吃虧（占比很高）時才建議，鞋子之外再補一件
  if (physical >= DAMAGE_SHARE + 0.1) add("armor", `敵方物理傷害很重（約 ${Math.round(physical * 100)}%）`);
  if (1 - physical >= DAMAGE_SHARE + 0.1) add("mr", `敵方魔法傷害很重（約 ${Math.round((1 - physical) * 100)}%）`);

  // 穿透：兩個以上敵人堆了護甲 / 魔抗
  const stacked = (k: "armor" | "mr", min: number) =>
    enemies.filter((e) => e.items.reduce((n, id) => n + (s.items[id]?.[k] ?? 0), 0) >= min);
  const armored = stacked("armor", 60);
  if (armored.length >= 2) add("armorPen", `${armored.map(name).join("、")} 堆了護甲`);
  const shielded = stacked("mr", 50);
  if (shielded.length >= 2) add("magicPen", `${shielded.map(name).join("、")} 堆了魔抗`);

  return { physical, next: nextCore(build, own), tips: tips.filter((t) => !own.has(t.id)) };
}

/** OP.GG 核心裝：在常見的組合（場數至少是最多那組的 20%）裡挑跟我現在最像的，給第一件還沒有的。 */
export function nextCore(build: MayhemBuild | null, own: Set<number>): Tip | null {
  const rows = build?.coreBuilds ?? [];
  if (!rows.length) return null;
  const top = Math.max(...rows.map((r) => r.play));
  const best = rows
    .filter((r) => r.play >= top * 0.2 && r.ids.some((id) => !own.has(id)))
    .map((r) => ({ r, overlap: r.ids.filter((id) => own.has(id)).length }))
    .sort((a, b) => b.overlap - a.overlap || b.r.play - a.r.play)[0]?.r;
  const id = best?.ids.find((id) => !own.has(id));
  return best && id ? { id, why: `OP.GG 核心裝（${best.play.toLocaleString()} 場）` } : null; // 全部出完是 null
}
