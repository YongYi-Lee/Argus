// 海克斯選卡：後端辨識出畫面上的卡名和位置（佔遊戲畫面的比例），這裡換成海克斯 id、
// 處理重骰（每個卡位分開記）、點擊位置、推薦哪張。

/** 後端送來的一張卡（"augment-cards"）。 */
export interface ReadCard {
  name: string;
  cx: number;
  top: number;
  h: number;
}

export interface Candidate {
  id: number;
  name: string;
}

export interface Card {
  id: number;
  /** 卡名文字的中心 x、上緣 y、行高（佔遊戲畫面比例）。 */
  cx: number;
  top: number;
  h: number;
}

/**
 * 卡名換成海克斯 id。同名的卡（不同模式各有一張）優先用 cands（這隻英雄 OP.GG 有資料的），
 * 沒有再用 all。找不到 id 的卡丟掉。
 */
export function toCards(read: ReadCard[], cands: Candidate[], all: Candidate[]): Card[] {
  const find = (name: string) => cands.find((c) => c.name === name) ?? all.find((c) => c.name === name);
  return read.flatMap((r) => {
    const c = find(r.name);
    return c ? [{ id: c.id, cx: r.cx, top: r.top, h: r.h }] : [];
  });
}

/**
 * 每個卡位分開記：這次讀到的卡蓋掉同一個位置（x 差不到 5% 畫面寬）的舊卡（重骰），
 * 這次沒讀到的位置保留舊的（滑鼠移上去的那張有金框、動畫，常常讀不到）。
 */
export function mergeCards(prev: Card[], next: Card[]): Card[] {
  const near = (a: Card, b: Card) => Math.abs(a.cx - b.cx) < 0.05;
  const kept = prev.filter((p) => !next.some((n) => near(n, p) || n.id === p.id));
  return [...kept, ...next].sort((a, b) => a.cx - b.cx);
}

/**
 * 卡片間距（佔畫面寬）：相鄰卡名中心距離的中位數，當作卡寬。aspect = 畫面寬 / 高。
 * 讀到的兩張中間可能還有沒讀到的卡（例如左右兩張讀到、中間那張沒讀到），所以用卡名字高估一個間距
 * （1080p 實測字高 0.019 畫面高、間距 0.192 畫面寬，約 18 倍），看讀到的距離是幾個間距。
 */
export function spacing(cards: Card[], aspect = 16 / 9): number {
  const gaps = cards.slice(1).map((c, i) => c.cx - cards[i].cx).sort((a, b) => a - b);
  const g = gaps[Math.floor(gaps.length / 2)];
  if (g === undefined) return 0.12;
  const hs = cards.map((c) => c.h).sort((a, b) => a - b);
  const est = (18 * hs[Math.floor(hs.length / 2)]) / aspect;
  if (!(est > 0)) return g;
  return g / Math.max(1, Math.round(g / est));
}

/**
 * 點的位置（佔畫面比例）在不在某張卡上。卡的範圍用卡名推算：左右各半個卡寬，
 * 上下從卡名往上一張卡寬、往下一張卡寬（含下面的重骰按鈕），抓寬一點。aspect = 畫面寬 / 高。
 */
export function onCard(cards: Card[], x: number, y: number, aspect: number): boolean {
  return hitCard(cards, x, y, aspect) !== null;
}

/** 點到哪張卡（沒點到卡回 null）。 */
export function hitCard(cards: Card[], x: number, y: number, aspect: number): Card | null {
  if (!cards.length) return null;
  const d = spacing(cards, aspect);
  const dh = d * aspect; // 卡寬換成佔畫面高的比例
  return cards.find((c) => Math.abs(x - c.cx) < d * 0.48 && y > c.top - dh && y < c.top + dh) ?? null;
}

/**
 * 點的是選卡還是重骰。實測 4K（卡名上緣 0.40、卡寬換算成高 0.34）：重骰按鈕點在 0.71，選卡點在卡面 0.60，
 * 以卡名往下 0.78 個卡寬（約 0.665）為界。用卡寬換算，不同解析度跟著縮放。
 */
export function clickKind(cards: Card[], x: number, y: number, aspect: number): { kind: "pick" | "reroll"; card: Card } | null {
  const card = hitCard(cards, x, y, aspect);
  if (!card) return null;
  const dh = spacing(cards, aspect) * aspect;
  return { kind: y > card.top + dh * 0.78 ? "reroll" : "pick", card };
}

export interface Rated {
  id: number;
  tier: number;
  popular: number;
}

/** 排序：tier 最好的在前（0 = S；5 = 樣本太少當最差），同 tier 看熱門度。 */
const better = (a: Rated, b: Rated) => (a.tier >= 5 ? 9 : a.tier) - (b.tier >= 5 ? 9 : b.tier) || b.popular - a.popular;

/** 每張海克斯在這隻英雄全部海克斯裡排第幾（1 起算），跟 OP.GG 的「x/y」一樣。 */
export function ranks(rated: Rated[]): Map<number, number> {
  return new Map([...rated].sort(better).map((a, i) => [a.id, i + 1]));
}

/** 三張裡推薦哪張：排名最前的那張。沒有資料的不推薦。 */
export function pick(cards: Card[], rated: Rated[]): number | null {
  const r = new Map(rated.map((a) => [a.id, a]));
  const known = cards.map((c) => r.get(c.id)).filter((a): a is Rated => !!a);
  if (!known.length) return null;
  known.sort(better);
  return known[0].id;
}
