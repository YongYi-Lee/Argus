// 聯盟戰棋：套路資料的型別，和裝備助手的計算（散件怎麼合最好、哪些先留）。資料來自 tft.rs（OP.GG + MetaTFT）。
// 不寫死任何英雄或裝備，全部從資料讀；判斷規則集中在 RULES，之後好調整。

export interface TftUnit {
  unit: string;
  star: number;
  items: string[];
  core: boolean;
  /** OP.GG 的優先順序：1 最先，沒有就是 null */
  priority: number | null;
  /** carry、tank、cap、other */
  role: string | null;
}
export interface TftComp {
  id: string;
  name: string;
  tier: string;
  avg: number;
  top4: number;
  win: number;
  /** 每場對局（8 人）平均有幾個人玩這套 */
  pick: number;
  count: number;
  small: boolean;
  level: number;
  /** 在幾級時開始大量刷（快速升等 8 之類） */
  strategyLevel: number;
  reroll: boolean;
  /** 1 容易、2 普通、3 困難 */
  difficulty: number;
  units: TftUnit[];
  traits: { trait: string; count: number; style: number }[];
  flex: string[];
  badges: { type: string; name: string; img: string; desc: string }[];
}
export interface TftData {
  set: number;
  patch: string;
  updatedAt: string;
  gameCount: number;
  fetchedAt: number;
  components: { id: string; name: string }[];
  /** from：兩個散件；空的表示不能合成（特殊裝、專屬道具）。 */
  items: Record<string, { name: string; from: string[]; emblem: boolean }>;
  /** OP.GG 的裝備名稱和圖片（只有套路用到的） */
  opItems: Record<string, { name: string; img: string }>;
  units: Record<string, { name: string; img: string; cost?: number }>;
  traits: Record<string, { name: string; img: string }>;
  comps: TftComp[];
}
/** 手上每種散件有幾個。 */
export type Bag = Record<string, number>;

export const RULES = {
  /** 第 1、2、3、4 順位英雄要的裝備的分數 */
  roleWeight: [100, 60, 35, 20],
  /** 同一隻英雄第二、三件裝備依序乘上這個（第一件最重要） */
  itemDecay: 0.9,
  /** 最常見的通用裝值多少分（其他依出現比例縮小） */
  generalWeight: 30,
  /** 第一、二階段：合裝能省血、維持連勝，合出來的分數乘上這個 */
  earlySlam: 1.6,
  /** 留著的散件是某件目標裝備缺的那一塊時，值那件裝備分數的這個比例 */
  holdValue: 0.45,
  /** 沒有對應目標的散件留著也有價值（之後好轉套路）；冷門裝要比兩個散件的這個值高才合 */
  flexHold: 7.5,
  /** 第一、二階段留散件的價值打折 */
  earlyHold: 0.6,
  /** 散件超過這麼多個時，先把最好的目標裝備直接合掉，剩下的再窮舉（10 個約 60 ms，每多 2 個慢 5 倍） */
  maxExact: 10,
};

export const ROLE_LABEL: Record<string, string> = { carry: "主C", tank: "坦克", cap: "副C" };
export const roleLabel = (role: string | null, rank: number) => (role && ROLE_LABEL[role]) || `第 ${rank + 1} 順位`;

/** 找不到中文名稱時（賽季剛換），把代號整理成看得懂的樣子。 */
const fallback = (id: string) => id.replace(/^DA_|^TFT\d*_/, "").replace(/\d+/g, "").replace(/_/g, " ").trim();
export const itemName = (d: TftData, id: string) => d.items[id]?.name || d.opItems[id]?.name || fallback(id);
export const unitName = (d: TftData, id: string) => d.units[id]?.name || fallback(id);
export const traitName = (d: TftData, id: string) => d.traits[id]?.name || fallback(id);
export const itemIcon = (d: TftData, id: string) => d.opItems[id]?.img ?? `https://c-tft-api.op.gg/img/set/${d.set}/tft-item/${id}.png`;
export const unitIcon = (d: TftData, id: string) => d.units[id]?.img ?? "";
export const traitIcon = (d: TftData, id: string) => d.traits[id]?.img ?? "";

const pairKey = (a: string, b: string) => (a < b ? `${a}|${b}` : `${b}|${a}`);

/** 兩個散件 → 成裝。 */
export function recipes(d: TftData): Map<string, string> {
  const m = new Map<string, string>();
  for (const [id, it] of Object.entries(d.items)) {
    if (it.from.length === 2) m.set(pairKey(it.from[0], it.from[1]), id);
  }
  return m;
}

/** 每件成裝出現在多少比例的對局（有任何一隻英雄帶它的套路，依場次加總）。 */
export function generality(d: TftData): Record<string, number> {
  const total = d.comps.reduce((s, c) => s + c.count, 0) || 1;
  const out: Record<string, number> = {};
  for (const c of d.comps) {
    const seen = new Set(c.units.flatMap((u) => u.items));
    for (const id of seen) if (d.items[id]?.from.length === 2) out[id] = (out[id] ?? 0) + c.count / total;
  }
  return out;
}

/** 有帶裝備的英雄，依 OP.GG 的優先順序排（沒寫順序的主C、坦克排前面）。 */
export function carriers(comp: TftComp): TftUnit[] {
  const roleOrder = (r: string | null) => ({ carry: 0, cap: 1, tank: 2 })[r ?? ""] ?? 3;
  return comp.units
    .filter((u) => u.items.length)
    .sort((a, b) => (a.priority ?? 99) - (b.priority ?? 99) || roleOrder(a.role) - roleOrder(b.role));
}

export interface Target {
  unit: string;
  item: string;
  /** 在 carriers 裡的順位 */
  rank: number;
  role: string | null;
  weight: number;
  /** 這隻英雄的第幾件裝備（從 0 開始） */
  slot: number;
}

/** 已經做好的成裝用「英雄|第幾件」標記（同一隻英雄可能要兩件一樣的）。 */
export const slotKey = (unit: string, k: number) => `${unit}|${k}`;

/** 套路裡每隻英雄要的、能合成的裝備，分數高的在前。done 裡的（已經有了）不算。 */
export function targets(d: TftData, comp: TftComp | null, done: Set<string> = new Set()): Target[] {
  if (!comp) return [];
  const out: Target[] = [];
  carriers(comp).forEach((u, rank) => {
    const base = RULES.roleWeight[rank] ?? RULES.roleWeight[RULES.roleWeight.length - 1];
    u.items.forEach((item, k) => {
      if (d.items[item]?.from.length === 2 && !done.has(slotKey(u.unit, k))) out.push({ unit: u.unit, item, rank, role: u.role, weight: base * RULES.itemDecay ** k, slot: k });
    });
  });
  return out.sort((a, b) => b.weight - a.weight);
}

export interface Crafted {
  item: string;
  from: [string, string];
  target: Target | null;
  score: number;
}
export interface Held {
  component: string;
  /** 為了哪件目標裝備留著（還差另一塊） */
  target: Target | null;
  missing: string | null;
  score: number;
}
export interface Plan {
  crafted: Crafted[];
  held: Held[];
  score: number;
}

/** 依目前的規則替一種「合哪些、留哪些」打分。 */
function evaluate(d: TftData, pairs: [string, string][], held: string[], ts: Target[], gen: Record<string, number>, rec: Map<string, string>, early: boolean): Plan {
  const used = new Set<number>();
  const maxGen = Math.max(0.0001, ...Object.values(gen));
  const crafted: Crafted[] = pairs.map(([a, b]) => {
    const item = rec.get(pairKey(a, b))!;
    const ti = ts.findIndex((t, i) => !used.has(i) && t.item === item);
    let score: number;
    let target: Target | null = null;
    if (ti >= 0) {
      used.add(ti);
      target = ts[ti];
      score = target.weight;
    } else {
      score = ((gen[item] ?? 0) / maxGen) * RULES.generalWeight;
      // 徽章沒有對應的套路就不太有用
      if (d.items[item]?.emblem) score *= 0.3;
    }
    if (early) score *= RULES.earlySlam;
    return { item, from: [a, b], target, score };
  });

  // 還沒做出來的目標裝備，用留著的散件認領缺的那一塊
  const pool = [...held];
  const out: Held[] = [];
  ts.forEach((t, i) => {
    if (used.has(i)) return;
    const [a, b] = d.items[t.item].from;
    for (const [mine, other] of [[a, b], [b, a]] as const) {
      const k = pool.indexOf(mine);
      if (k < 0) continue;
      pool.splice(k, 1);
      out.push({ component: mine, target: t, missing: other, score: t.weight * RULES.holdValue * (early ? RULES.earlyHold : 1) });
      used.add(i);
      return;
    }
  });
  for (const c of pool) out.push({ component: c, target: null, missing: null, score: RULES.flexHold * (early ? RULES.earlyHold : 1) });
  const score = crafted.reduce((s, c) => s + c.score, 0) + out.reduce((s, h) => s + h.score, 0);
  return { crafted, held: out, score };
}

/** 上一次 plans 試了幾種分法（測試、記錄用）。 */
export let lastLeaves = 0;

/** 窮舉手上散件所有的合法（不重複），回傳分數最高的幾種。 */
export function plans(d: TftData, bag: Bag, comp: TftComp | null, early: boolean, limit = 3, done: Set<string> = new Set()): Plan[] {
  const rec = recipes(d);
  const ts = targets(d, comp, done);
  const gen = generality(d);
  const left: Bag = { ...bag };
  const pairs: [string, string][] = [];
  // 散件太多時窮舉會太慢：先把分數最高、現在就做得出來的裝備直接合掉
  const size = () => Object.values(left).reduce((s, n) => s + Math.max(0, n), 0);
  const takeable = (a: string, b: string) => (a === b ? (left[a] ?? 0) >= 2 : (left[a] ?? 0) > 0 && (left[b] ?? 0) > 0);
  const byGeneral = Object.keys(gen).filter((id) => !d.items[id].emblem).sort((a, b) => gen[b] - gen[a]);
  const order = [...ts.map((t) => t.item), ...byGeneral];
  while (size() > RULES.maxExact) {
    const item = order.find((id) => takeable(d.items[id].from[0], d.items[id].from[1]));
    if (!item) break;
    order.splice(order.indexOf(item), 1);
    const [a, b] = d.items[item].from;
    left[a]--;
    left[b]--;
    pairs.push([a, b]);
  }
  const ids = d.components.map((c) => c.id).filter((id) => (left[id] ?? 0) > 0);
  const counts = ids.map((id) => left[id]);
  // 只留分數最高的幾種；全部存起來的話，散件一多會吃光記憶體
  const top: Plan[] = [];
  let leaves = 0;
  const held: string[] = [];
  const canMake = (a: string, b: string) => rec.has(pairKey(a, b));

  // 依散件順序處理：第 i 種先決定幾對自己合自己，剩下的分給後面的散件或留著，每種組合只會出現一次
  const rec_ = (i: number) => {
    if (i === ids.length) {
      leaves++;
      const p = evaluate(d, pairs, held, ts, gen, rec, early);
      const better = (a: Plan, b: Plan) => a.score > b.score || (a.score === b.score && a.crafted.length > b.crafted.length);
      if (top.length < limit || better(p, top[top.length - 1])) {
        let k = top.length;
        while (k > 0 && better(p, top[k - 1])) k--;
        top.splice(k, 0, p);
        if (top.length > limit) top.pop();
      }
      return;
    }
    const c = counts[i];
    if (!c) return rec_(i + 1);
    const maxSelf = canMake(ids[i], ids[i]) ? Math.floor(c / 2) : 0;
    for (let p = 0; p <= maxSelf; p++) {
      for (let k = 0; k < p; k++) pairs.push([ids[i], ids[i]]);
      counts[i] = 0;
      spread(i, i + 1, c - 2 * p);
      counts[i] = c;
      pairs.length -= p;
    }
  };
  const spread = (i: number, j: number, r: number) => {
    if (j === ids.length || r === 0) {
      for (let k = 0; k < r; k++) held.push(ids[i]);
      rec_(i + 1);
      held.length -= r;
      return;
    }
    const max = canMake(ids[i], ids[j]) ? Math.min(r, counts[j]) : 0;
    for (let q = 0; q <= max; q++) {
      counts[j] -= q;
      for (let k = 0; k < q; k++) pairs.push([ids[i], ids[j]]);
      spread(i, j + 1, r - q);
      pairs.length -= q;
      counts[j] += q;
    }
  };
  rec_(0);
  lastLeaves = leaves;
  // 每對散件只對到一件成裝，所以不同的分法合出來的東西一定不同，不用再去重複
  return top;
}

export interface Need {
  target: Target;
  /** 兩個散件，各自有沒有（依分數高的目標先分） */
  parts: { id: string; have: boolean }[];
}

/** 套路要的每件裝備還差哪些散件。手上的散件先分給分數高的。 */
export function needs(d: TftData, bag: Bag, comp: TftComp | null, done: Set<string> = new Set()): Need[] {
  const left = { ...bag };
  return targets(d, comp, done).map((t) => ({
    target: t,
    parts: d.items[t.item].from.map((id) => {
      const have = (left[id] ?? 0) > 0;
      if (have) left[id]--;
      return { id, have };
    }),
  }));
}
