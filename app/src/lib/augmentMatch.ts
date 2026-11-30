// 海克斯選卡辨識：後端 OCR 讀出畫面中間的文字行（位置是佔遊戲畫面的比例），
// 這裡比對海克斯名稱，找出現在畫面上的那幾張卡和位置。
// OCR 中文字之間會夾空格、偶爾錯一兩個字，所以去掉空白和符號後做模糊比對。

export interface OcrLine {
  text: string;
  x: number;
  y: number;
  w: number;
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

export const norm = (s: string) => s.normalize("NFKC").replace(/[\s\p{P}\p{S}]/gu, "");

/**
 * 編輯距離（a 是 OCR 讀到的，b 是名稱）。除了一般的增、刪、改，另外把「a 的兩個字對到 b 的一個字」
 * 算一個錯：OCR 常把左右結構的字拆成兩半，例如「線」讀成「糹泉」。
 */
function distance(a: string, b: string): number {
  const A = [...a];
  const B = [...b];
  let prev2: number[] | null = null;
  let prev = Array.from({ length: B.length + 1 }, (_, i) => i);
  for (let i = 1; i <= A.length; i++) {
    const cur = [i];
    for (let j = 1; j <= B.length; j++) {
      cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (A[i - 1] === B[j - 1] ? 0 : 1));
      if (prev2) cur[j] = Math.min(cur[j], prev2[j - 1] + 1);
    }
    prev2 = prev;
    prev = cur;
  }
  return prev[B.length];
}

/** 這行文字是不是這個名稱，回傳錯字數（越小越像），不像就回 null。 */
export function score(line: string, name: string): number | null {
  if (!name) return null;
  if (line === name) return 0;
  const n = [...name].length;
  const l = [...line].length;
  // 卡名獨立一行，長度差太多就是別的文字（說明文字裡剛好有這個詞）
  if (Math.abs(l - n) > Math.max(1, Math.floor(n / 4))) return null;
  if (n < 3) return null; // 兩個字的名稱只接受完全一樣
  const d = distance(line, name);
  return d <= Math.floor(n / 4) ? d : null;
}

/**
 * OCR 固定讀錯的卡名（去掉空白符號後）→ 正確名稱。同一張卡每次都讀成一樣的錯字，直接對照最準。
 * 新的錯法看 perf.log 的 augment_miss 和 ocr_miss 資料夾的截圖再補。
 */
export const ALIASES: Record<string, string> = {
  冫冫丿山: "溢流",
  冫笽丿山: "溢流",
  奏嘕曲: "奏鳴曲",
  旯起來: "亮起來",
  飠欠血: "飲血",
};

const center = (l: OcrLine) => l.x + l.w / 2;
/** 跟這排卡同一高度（卡名上緣差不到 1.2% 畫面高）。 */
const sameRow = (l: OcrLine, cards: Card[]) => cards.some((c) => Math.abs(l.y - c.top) < 0.012);
/** 這行就是某張已對上的卡（中心差不到 4% 畫面寬）。 */
const isCard = (l: OcrLine, cards: Card[]) => cards.some((c) => Math.abs(center(l) - c.cx) < 0.04);

/**
 * 從 OCR 結果找出畫面上的海克斯卡。至少要有兩張卡、而且大致在同一高度才算選卡中，
 * 避免畫面上剛好出現一個名稱（聊天、技能說明）就誤判。結果由左到右。
 * 候選名單只用這隻英雄 OP.GG 有資料的海克斯（遊戲不會給的不列，例如沒魔力的英雄不會有「溢流」）。
 */
export function matchCards(lines: OcrLine[], cands: Candidate[]): Card[] {
  const names = cands.map((c) => ({ id: c.id, n: norm(c.name) })).filter((c) => c.n);
  const found = new Map<number, { card: Card; d: number }>();
  const add = (line: OcrLine, id: number, d: number) => {
    const card = { id, cx: center(line), top: line.y, h: line.h };
    const old = found.get(id);
    if (!old || d < old.d) found.set(id, { card, d });
  };
  for (const line of lines) {
    const raw = norm(line.text);
    if (!raw) continue;
    const t = ALIASES[raw] ?? raw;
    let best: { id: number; d: number } | null = null;
    for (const c of names) {
      const d = score(t, c.n);
      if (d !== null && (!best || d < best.d)) best = { id: c.id, d };
    }
    if (best) add(line, best.id, best.d);
  }
  // 後端會送兩種縮小倍數讀到的字，同一個位置可能對上兩個不同名稱：留錯字少的
  const cards: Card[] = [];
  for (const f of [...found.values()].sort((a, b) => a.d - b.d)) {
    if (!cards.some((c) => Math.abs(c.cx - f.card.cx) < 0.04 && Math.abs(c.top - f.card.top) < 0.012)) cards.push(f.card);
  }
  if (cards.length < 2) return [];
  // 以出現最多的高度為準，留下同一排的卡
  const row = cards
    .map((c) => cards.filter((o) => Math.abs(o.top - c.top) < 0.04))
    .sort((a, b) => b.length - a.length)[0];
  if (row.length < 2) return [];
  // 同一排還有沒對上的字：已經確定是選卡畫面，放寬到 2–4 個字的名稱錯 1 個字（或 1 個拆字）、
  // 5 個字以上錯 2 個（「瘋狂科學家」讀成「風王科學家」）。只在夠像的名稱剛好一個時才算，免得猜錯。
  for (const line of lines) {
    const t = norm(line.text);
    if (!t || !sameRow(line, row) || isCard(line, row)) continue;
    const near = names.filter((c) => {
      const n = [...c.n].length;
      const max = n >= 5 ? 2 : 1;
      return n >= 2 && Math.abs([...t].length - n) <= max && !row.some((r) => r.id === c.id) && distance(t, c.n) <= max;
    });
    if (near.length === 1) row.push({ id: near[0].id, cx: center(line), top: line.y, h: line.h });
  }
  row.sort((a, b) => a.cx - b.cx);
  // 卡片很寬，相鄰兩張的卡名至少隔 8% 畫面寬；擠在一起的是聊天、擊殺訊息之類
  if (row.some((c, i) => i > 0 && c.cx - row[i - 1].cx < 0.08)) return [];
  return row.slice(0, 4);
}

/**
 * 跟對上的卡同一排、像卡名（2–8 個字、有中文）卻沒對上的文字：多半是讀錯字，存截圖之後補進 ALIASES。
 */
export function misses(lines: OcrLine[], cards: Card[]): string[] {
  if (cards.length < 2) return [];
  return lines
    .filter((l) => sameRow(l, cards) && !isCard(l, cards))
    .map((l) => norm(l.text))
    .filter((t) => [...t].length >= 2 && [...t].length <= 8 && /\p{Script=Han}/u.test(t));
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
