// 戰犯分析：每個人在自己隊上的貢獻分（隊伍平均 = 100），分最低的就是戰犯。
// 從 Python 版 lolstats/stats.py 的 blame() 移植，另外加上 SGP 才有的數據：
// 好鉤、單殺、救隊友、多殺、推塔，以及真實的補隊友補血 + 護盾（不再用估計值）。
//
// 兩種比法：
// - 跟同英雄平常比：本機這個模式有足夠資料時用。拿這個人每分鐘的數據，跟同英雄、同打法的期望值比；
//   樣本少時往上一層借（英雄+打法 → 英雄 → 職業 → 全體），強度約等於借 5 場。
// - 跟隊友比：資料不夠時用。每項數據跟隊伍平均比。

import type { Match, Participant, RawGame } from "./match";
import type { StaticData } from "./static";

export const BLAME_FLOOR = 80; // 低於這個分數才會被點名戰犯 / 躺贏
const SHRINK_K = 5;
const MIN_BASE_ROWS = 10;

export type BuildType = "輔助" | "AP" | "AD" | "坦" | "";
export type BlameTag = "" | "MVP" | "盡力了" | "戰犯" | "躺贏";

export interface BlameResult {
  participantId: number;
  score: number;
  cons: string[];
  pros: string[];
  tag: BlameTag;
  /** 跟同英雄比時，同英雄同打法的樣本數；跟隊友比時是 null */
  baseN: number | null;
  build: BuildType;
}

// ---------------------------------------------------------------- 數據項目
const n = (v: unknown) => (typeof v === "number" ? v : 0);

type MetricKey =
  | "ka" | "dmg" | "util" | "tank" | "cc" | "tower" | "gold" | "eff"
  | "knock" | "solo" | "save" | "multi" | "csAdv" | "dive" | "under" | "deaths";
const KEYS: MetricKey[] = [
  "ka", "dmg", "util", "tank", "cc", "tower", "gold", "eff", "knock", "solo", "save", "multi", "csAdv", "dive", "under", "deaths",
];
/** 這些本身就是整場的比值或最大值，不除以分鐘數。 */
const PER_GAME: Set<MetricKey> = new Set(["eff", "csAdv"]);

const RAW: Record<MetricKey, (p: RawGame) => number> = {
  ka: (p) => n(p.kills) + n(p.assists),
  dmg: (p) => n(p.totalDamageDealtToChampions),
  util: (p) => n(p.totalHealsOnTeammates) + n(p.totalDamageShieldedOnTeammates),
  tank: (p) => n(p.totalDamageTaken) + n(p.damageSelfMitigated),
  cc: (p) => n(p.timeCCingOthers),
  tower: (p) => n(p.damageDealtToTurrets),
  gold: (p) => n(p.goldEarned),
  // 傷害經濟效率：每 1 金造成多少傷害（LeagueAkari 的「效率」標籤同一個算法）
  eff: (p) => n(p.totalDamageDealtToChampions) / (n(p.goldEarned) || 1),
  csAdv: (p) => Math.max(n(p.challenges?.maxCsAdvantageOnLaneOpponent), 0),
  dive: (p) => n(p.challenges?.killsNearEnemyTurret),
  under: (p) => n(p.challenges?.killsUnderOwnTurret),
  knock: (p) => n(p.challenges?.knockEnemyIntoTeamAndKill),
  solo: (p) => n(p.challenges?.soloKills),
  save: (p) => n(p.challenges?.saveAllyFromDeath),
  // 多殺換算成「多殺掉的人數」：雙殺 1、三殺 2、四殺 3、五殺 5（API 的雙殺次數本身就包含了三殺以上）
  multi: (p) => n(p.doubleKills) + n(p.tripleKills) + n(p.quadraKills) + 2 * n(p.pentaKills),
  deaths: (p) => n(p.deaths),
};

const LABEL: Record<MetricKey, string> = {
  ka: "擊殺+助攻", dmg: "傷害", util: "補隊友+護盾", tank: "承受傷害", cc: "控場", tower: "推塔",
  gold: "經濟", eff: "傷害經濟效率", knock: "好鉤", solo: "單殺", save: "救隊友", multi: "多殺",
  csAdv: "對線補刀領先", dive: "越塔擊殺", under: "塔下擊殺", deaths: "死亡",
};

/** 跟同英雄比時各項的基本權重（死亡另外扣分）。 */
const BASE_WEIGHTS: Partial<Record<MetricKey, number>> = {
  ka: 0.3, dmg: 0.3, util: 0.25, tank: 0.15, cc: 0.08, tower: 0.05, gold: 0.05, eff: 0.06,
  knock: 0.05, solo: 0.04, save: 0.04, multi: 0.03, csAdv: 0.04, dive: 0.03, under: 0.03,
};
/** 偶發事件：這種打法平常就常做（重要度 ≥ 1）才計分，不然一次兩次就會大幅影響分數。 */
const EVENT: Set<MetricKey> = new Set(["tower", "knock", "solo", "save", "multi", "csAdv", "dive", "under"]);
/** 跟隊友比時，偶發事件的權重（隊上有人做到才比）。 */
const TEAM_EVENTS: [MetricKey, number][] = [
  ["tower", 0.05], ["knock", 0.05], ["solo", 0.04], ["save", 0.04], ["multi", 0.03], ["csAdv", 0.04], ["dive", 0.03], ["under", 0.03],
];

type Vec = Record<MetricKey, number>;
const zero = (): Vec => Object.fromEntries(KEYS.map((k) => [k, 0])) as Vec;

function perMin(p: RawGame, durS: number): Vec {
  const m = Math.max(durS / 60, 1);
  return Object.fromEntries(KEYS.map((k) => [k, RAW[k](p) / (PER_GAME.has(k) ? 1 : m)])) as Vec;
}

const ratio = (x: number, mean: number, cap = 2.5) => (mean > 0 ? Math.min(x / mean, cap) : 1);

// ---------------------------------------------------------------- 打法 / 職業
// 補師裝（月之石、熾灼魔器、贖罪神石、流水之杖、希利亞的迴響、破曉之核、蘇瑞亞的戰歌、米凱的祝福），
// 沿用 Python 版對 16.23.1 item.json 核對過的清單。
const ENCHANTER_ITEMS = new Set([6617, 3504, 3107, 6616, 6620, 6621, 2065, 3222]);

export function buildType(items: number[], s: StaticData): BuildType {
  const c = { 輔助: 0, AP: 0, AD: 0, 坦: 0 };
  for (const id of items) {
    const it = s.items[id];
    if (!id || !it) continue;
    const tags = new Set(it.tags ?? []);
    const completed = !it.into && it.gold >= 900 && !tags.has("Consumable") && !tags.has("Trinket");
    if (!completed || tags.has("Boots")) continue;
    const ap = tags.has("SpellDamage");
    const ad = tags.has("Damage") || tags.has("CriticalStrike") || tags.has("AttackSpeed");
    if (ENCHANTER_ITEMS.has(id)) c.輔助 += 1;
    else if (ap && ad) {
      c.AP += 0.5;
      c.AD += 0.5;
    } else if (ap) c.AP += 1;
    else if (ad) c.AD += 1;
    else if (tags.has("Health") || tags.has("Armor") || tags.has("SpellBlock")) c.坦 += 1;
  }
  if (c.輔助 && c.輔助 * 2 >= c.AP + c.AD) return "輔助"; // 補師裝至少是輸出裝的一半
  const best = (["AP", "AD", "坦"] as const).reduce((a, b) => (c[b] > c[a] ? b : a));
  return c[best] ? best : "";
}

const itemsOf = (p: RawGame) => [0, 1, 2, 3, 4, 5, 6].map((i) => n(p[`item${i}`]));
const champClass = (s: StaticData, cid: number) => s.champions[cid]?.tags?.[0] || "?";

// ---------------------------------------------------------------- 同英雄基準
interface Bucket {
  n: number;
  sum: Vec;
}

export interface Baseline {
  queue: number;
  buckets: Map<string, Bucket>;
  matchIds: Set<string>;
  s: StaticData;
}

/** 後端 `baseline_rows` 的一列：一場對局。 */
export interface BaselineGame {
  m: string;
  q: number;
  d: number;
  p: RawGame[];
}

function bucketKeys(p: RawGame, s: StaticData): string[] {
  const cid = n(p.championId);
  const b = buildType(itemsOf(p), s);
  const keys = [`c:${cid}`, `k:${champClass(s, cid)}`, "all"];
  if (b) keys.push(`cb:${cid}:${b}`, `b:${b}`);
  return keys;
}

/** 每個模式一份基準：本機所有對局裡所有玩家（不只自己）的每分鐘數據總和。 */
export function buildBaselines(games: BaselineGame[], s: StaticData): Map<number, Baseline> {
  const out = new Map<number, Baseline>();
  for (const g of games) {
    if (g.d < 300) continue; // 重開、太短的不算
    let base = out.get(g.q);
    if (!base) out.set(g.q, (base = { queue: g.q, buckets: new Map(), matchIds: new Set(), s }));
    base.matchIds.add(g.m);
    for (const p of g.p) {
      const v = perMin(p, g.d);
      for (const key of bucketKeys(p, s)) {
        let b = base.buckets.get(key);
        if (!b) base.buckets.set(key, (b = { n: 0, sum: zero() }));
        b.n += 1;
        for (const k of KEYS) b.sum[k] += v[k];
      }
    }
  }
  return out;
}

/** 回傳（這個人的期望值, 全體平均, 同英雄同打法的樣本數）。own = 這場自己的數據，要從總和扣掉。 */
function expected(base: Baseline, cid: number, build: BuildType, own: Vec | null): [Vec, Vec, number] {
  const get = (key: string): [number, Vec] => {
    const b = base.buckets.get(key);
    if (!b) return [0, zero()];
    const sub = own && b.n > 0 ? 1 : 0;
    const sum = zero();
    for (const k of KEYS) sum[k] = b.sum[k] - (sub && own ? own[k] : 0);
    return [b.n - sub, sum];
  };
  const shrink = (key: string, prior: Vec): [number, Vec] => {
    const [cnt, s] = get(key);
    const v = zero();
    for (const k of KEYS) v[k] = (s[k] + SHRINK_K * prior[k]) / (cnt + SHRINK_K);
    return [cnt, v];
  };
  const [nAll, sAll] = get("all");
  const all = zero();
  for (const k of KEYS) all[k] = nAll ? sAll[k] / nAll : 0;
  const [, cls] = shrink(`k:${champClass(base.s, cid)}`, all);
  const [nCh, ch] = shrink(`c:${cid}`, cls);
  if (!build) return [ch, all, nCh];
  const [, bMean] = shrink(`b:${build}`, all);
  const prior = zero();
  for (const k of KEYS) prior[k] = (ch[k] + bMean[k]) / 2;
  const [nCb, cb] = shrink(`cb:${cid}:${build}`, prior);
  return [cb, all, nCb];
}

function scoreVsChamp(p: Participant, m: Match, base: Baseline) {
  const build = buildType(p.items, base.s);
  const v = perMin(p.raw, m.duration);
  const [exp, glob, baseN] = expected(base, p.championId, build, base.matchIds.has(m.matchId) ? v : null);
  const who = build ? `這隻英雄（${build}）` : "這隻英雄";
  let num = 0;
  let den = 0;
  const cons: [number, string][] = [];
  const pros: [number, string][] = [];
  for (const [k, w] of Object.entries(BASE_WEIGHTS) as [MetricKey, number][]) {
    if (exp[k] <= 1e-6 || glob[k] <= 1e-6) continue;
    const imp = Math.min(Math.max(exp[k] / glob[k], 0.3), 3); // 這種打法平常多會做這件事 → 這項佔多重
    // 補隊友：出輔助裝才算；看不出打法時只算明顯是補師的英雄（樣本少時期望值會混到同英雄其他打法）
    if (k === "util" && !((build === "輔助" && imp >= 0.8) || (!build && imp >= 1.5))) continue;
    if ((k === "cc" || EVENT.has(k)) && imp < 1) continue;
    const r = ratio(v[k], exp[k]);
    num += w * imp * r;
    den += w * imp;
    if (imp >= 0.8 && r < 0.7 && !EVENT.has(k)) cons.push([r, `${LABEL[k]}只有${who}平常的 ${Math.round(r * 100)}%`]);
    else if (imp >= 0.8 && r >= 1.4) pros.push([-r, `${LABEL[k]}是平常的 ${Math.round(r * 100)}%`]);
  }
  let score = den ? (num / den) * 100 : 100;
  const d = p.deaths;
  const ed = (exp.deaths * m.duration) / 60;
  if (ed > 0) {
    const dr = ratio(d, ed);
    score -= 30 * (dr - 1);
    if (dr >= 1.5 && d >= 6) cons.unshift([0, `死 ${d} 次，${who}平常約 ${Math.round(ed)} 次`]);
    else if (dr <= 0.6 && ed >= 4) pros.unshift([0, `只死 ${d} 次（平常約 ${Math.round(ed)} 次）`]);
  }
  const sorted = (xs: [number, string][]) => xs.sort((a, b) => a[0] - b[0]).map((x) => x[1]);
  return { score, cons: sorted(cons), pros: sorted(pros), baseN, build };
}

// ---------------------------------------------------------------- 跟隊友比
function scoreVsTeam(p: Participant, t: Participant[], m: Match, roles: boolean, opp?: Participant) {
  const mean = (f: (x: Participant) => number) => t.reduce((a, x) => a + f(x), 0) / t.length;
  const minutes = Math.max(m.duration / 60, 1);
  const util = (x: Participant) => x.healsOnTeammates + x.shieldOnTeammates;
  const out = (x: Participant) => x.damage + util(x); // 輸出 = 傷害 + 補隊友
  const tank = (x: Participant) => x.damageTaken + x.selfMitigated;
  const obj = (x: Participant) => n(x.raw.damageDealtToObjectives);
  const csMin = (x: Participant) => x.cs / minutes;
  const ev = (k: MetricKey) => (x: Participant) => RAW[k](x.raw);

  const u = util(p);
  const healer = u >= Math.max(0.4 * p.damage, 3000); // 補盾型（不管有沒有分路）
  const posSup = roles && p.position === "UTILITY";
  const sup = posSup || healer;

  const parts: Record<string, [number, number]> = {
    ka: [0.3, ratio(p.kills + p.assists, mean((x) => x.kills + x.assists))],
    dmg: [healer || !sup ? 0.3 : 0.15, ratio(out(p), mean(out))],
    tank: [0.15, ratio(tank(p), mean(tank))],
    cc: [0.08, ratio(p.timeCCingOthers, mean((x) => x.timeCCingOthers))],
    gold: [0.05, ratio(p.goldEarned, mean((x) => x.goldEarned))],
    eff: [0.06, ratio(RAW.eff(p.raw), mean((x) => RAW.eff(x.raw)))],
  };
  if (roles) {
    parts.obj = [0.1, ratio(obj(p), mean(obj))];
    parts.vis = [posSup ? 0.25 : 0.08, ratio(p.visionScore, mean((x) => x.visionScore))];
    if (!posSup) parts.cs = [0.12, ratio(csMin(p), mean(csMin))];
  }
  // 偶發事件：隊上有人做到才比
  for (const [k, w] of TEAM_EVENTS) {
    const avg = mean(ev(k));
    if (avg > 0) parts[k] = [w, ratio(ev(k)(p), avg)];
  }
  const ws = Object.values(parts);
  let score = (ws.reduce((a, [w, v]) => a + w * v, 0) / ws.reduce((a, [w]) => a + w, 0)) * 100;
  const mD = mean((x) => x.deaths);
  if (mD) score -= 30 * (ratio(p.deaths, mD) - 1);

  const cons: string[] = [];
  const pros: string[] = [];
  const teamDmg = Math.max(t.reduce((a, x) => a + x.damage, 0), 1);
  const share = p.damage / teamDmg;
  const mKp = mean((x) => x.killParticipation);
  const maxD = Math.max(...t.map((x) => x.deaths));
  if (p.deaths === maxD && p.deaths >= 1.4 * Math.max(mD, 1)) cons.push(`死 ${p.deaths} 次，隊上最多`);
  if (!sup && share < 0.6 / t.length) cons.push(`傷害只佔隊伍 ${Math.round(share * 100)}%`);
  if (p.killParticipation < mKp - 0.2) cons.push(`參戰率 ${Math.round(p.killParticipation * 100)}%（隊伍平均 ${Math.round(mKp * 100)}%）`);
  if (parts.dmg[1] < 0.6 && parts.tank[1] < 0.6) cons.push("沒輸出也沒坦");
  if (opp && !posSup && csMin(p) < csMin(opp) - 1.5)
    cons.push(`CS/分 ${csMin(p).toFixed(1)}，對位 ${csMin(opp).toFixed(1)}`);
  if (posSup && p.visionScore < 0.7 * mean((x) => x.visionScore)) cons.push(`輔助視野只有 ${p.visionScore}`);
  if (p.damageGoldEfficiency < 0.6 * mean((x) => x.damageGoldEfficiency) && !sup)
    cons.push(`傷害經濟效率只有隊伍平均的 ${Math.round((p.damageGoldEfficiency / (mean((x) => x.damageGoldEfficiency) || 1)) * 100)}%`);
  if (!cons.length && score < 100) {
    // 低於平均但沒有特別突出的問題 → 列出落後隊伍平均最多的項目
    const labels: Record<string, string> = { ...LABEL, dmg: "傷害（含補隊友）", obj: "打目標", vis: "視野", cs: "CS" };
    for (const [k, [, v]] of Object.entries(parts).sort((a, b) => a[1][1] - b[1][1]))
      if (v < 0.8 && !EVENT.has(k as MetricKey)) cons.push(`${labels[k]}只有隊伍平均的 ${Math.round(v * 100)}%`);
    if (mD && p.deaths > 1.25 * mD) cons.push(`死 ${p.deaths} 次，比隊伍平均 ${mD.toFixed(1)} 多`);
  }
  const mUtil = mean(util);
  if (u >= 3000 && ratio(u, mUtil) >= 1.5) pros.push(`幫隊友補血+護盾 ${u.toLocaleString()}`);
  if (p.timeCCingOthers >= 15 && ratio(p.timeCCingOthers, mean((x) => x.timeCCingOthers)) >= 1.8) pros.push(`控場 ${p.timeCCingOthers} 秒`);
  if (share >= 1.4 / t.length) pros.push(`傷害佔隊伍 ${Math.round(share * 100)}%`);
  if (p.killParticipation >= Math.max(mKp + 0.15, 0.6)) pros.push(`參戰率 ${Math.round(p.killParticipation * 100)}%`);
  if (parts.tank[1] >= 1.5) pros.push(`扛了 ${tank(p).toLocaleString()} 傷害`);
  if (p.deaths <= Math.max(mD * 0.5, 1) && mD >= 3) pros.push(`只死 ${p.deaths} 次`);
  if ((p.knockEnemyIntoTeamAndKill ?? 0) >= 6) pros.push(`好鉤 ${p.knockEnemyIntoTeamAndKill} 次`);
  if ((p.saveAllyFromDeath ?? 0) >= 2) pros.push(`救了隊友 ${p.saveAllyFromDeath} 次`);
  if ((p.maxCsAdvantageOnLaneOpponent ?? 0) >= 40) pros.push(`補刀最多領先對位 ${Math.round(p.maxCsAdvantageOnLaneOpponent!)}`);
  if (parts.eff[1] >= 1.4) pros.push(`傷害經濟效率是隊伍平均的 ${Math.round(parts.eff[1] * 100)}%`);
  return { score, cons, pros };
}

// ---------------------------------------------------------------- 召喚峽谷前期（要時間軸）
export const EARLY_MIN = 14; // 「前期」的分界（分鐘）

/** 回傳（前 14 分鐘死亡次數, 14 分時的經濟），key 都是 participantId。 */
export function earlyStats(timeline: RawGame): { deaths: Map<number, number>; gold: Map<number, number> } {
  const deaths = new Map<number, number>();
  let gold = new Map<number, number>();
  const cut = EARLY_MIN * 60000;
  for (const fr of timeline.frames ?? []) {
    if (n(fr.timestamp) <= cut)
      gold = new Map(Object.entries<RawGame>(fr.participantFrames ?? {}).map(([k, v]) => [Number(k), n(v.totalGold)]));
    for (const e of fr.events ?? [])
      if (e.type === "CHAMPION_KILL" && n(e.timestamp) <= cut) deaths.set(n(e.victimId), (deaths.get(n(e.victimId)) ?? 0) + 1);
  }
  return { deaths, gold };
}

/** 前 14 分鐘死太多扣分；14 分時跟對位的經濟差，每 1000 金 ±4 分，最多 ±12。 */
function applyEarly(r: { score: number; cons: string[]; pros: string[] }, p: Participant, t: Participant[], opp: Participant | undefined, early: ReturnType<typeof earlyStats>) {
  const mEd = t.reduce((a, x) => a + (early.deaths.get(x.participantId) ?? 0), 0) / t.length;
  const ed = early.deaths.get(p.participantId) ?? 0;
  if (ed >= 3 && ed >= 1.5 * Math.max(mEd, 1)) {
    r.cons.push(`前 ${EARLY_MIN} 分鐘死 ${ed} 次`);
    r.score -= 4 * (ed - Math.max(mEd, 1));
  }
  if (opp) {
    const diff = (early.gold.get(p.participantId) ?? 0) - (early.gold.get(opp.participantId) ?? 0);
    r.score += Math.max(Math.min((diff / 1000) * 4, 12), -12);
    if (diff <= -1500) r.cons.push(`${EARLY_MIN} 分經濟落後對位 ${(-diff).toLocaleString()}`);
    else if (diff >= 1500) r.pros.push(`${EARLY_MIN} 分經濟領先對位 ${diff.toLocaleString()}`);
  }
}

// ---------------------------------------------------------------- 主程式
/** 競技場、重開、中止的對局不算，回傳空陣列。有時間軸（召喚峽谷）時再看前期死亡和對位經濟差。 */
export function blame(m: Match, baselines?: Map<number, Baseline>, timeline?: RawGame | null): BlameResult[] {
  if (m.isArena || m.participants.length === 0) return [];
  if (m.participants.every((p) => p.result === "remake" || p.result === "abort")) return [];
  const roles = m.gameMode === "CLASSIC" && m.participants.every((p) => p.position);
  const base = baselines?.get(m.queueId);
  const useBase = Boolean(base && (base.buckets.get("all")?.n ?? 0) > MIN_BASE_ROWS);
  const early = roles && timeline ? earlyStats(timeline) : null;
  const oppOf = (p: Participant) =>
    roles ? m.participants.find((x) => x.teamId !== p.teamId && x.position === p.position) : undefined;

  const out: BlameResult[] = [];
  for (const team of m.teams) {
    const t = m.participants.filter((p) => p.teamKey === team.teamKey);
    const mKp = t.reduce((a, x) => a + x.killParticipation, 0) / t.length;
    const rows = t.map((p) => {
      const opp = oppOf(p);
      let r: { score: number; cons: string[]; pros: string[]; baseN: number | null; build: BuildType };
      if (useBase && base) {
        r = scoreVsChamp(p, m, base);
        // 跟同英雄比的時候，隊友之間只看參戰率
        if (p.killParticipation < mKp - 0.2) r.cons.push(`參戰率 ${Math.round(p.killParticipation * 100)}%（隊伍平均 ${Math.round(mKp * 100)}%）`);
        else if (p.killParticipation >= Math.max(mKp + 0.15, 0.6)) r.pros.push(`參戰率 ${Math.round(p.killParticipation * 100)}%`);
      } else {
        r = { ...scoreVsTeam(p, t, m, roles, opp), baseN: null, build: "" };
      }
      if (early) applyEarly(r, p, t, opp, early);
      return { p, ...r };
    });
    const results: BlameResult[] = rows.map((r) => ({
      participantId: r.p.participantId,
      score: Math.max(Math.round(r.score), 0),
      cons: r.cons,
      pros: r.pros,
      tag: "",
      baseN: r.baseN,
      build: r.build,
    }));
    const won = t[0].win;
    const best = results.reduce((a, b) => (b.score > a.score ? b : a));
    const worst = results.reduce((a, b) => (b.score < a.score ? b : a));
    best.tag = won ? "MVP" : "盡力了";
    if (worst.score < BLAME_FLOOR) worst.tag = won ? "躺贏" : "戰犯";
    out.push(...results);
  }
  return out;
}
