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

function distance(a: string, b: string): number {
  const A = [...a];
  const B = [...b];
  let prev = Array.from({ length: B.length + 1 }, (_, i) => i);
  for (let i = 1; i <= A.length; i++) {
    const cur = [i];
    for (let j = 1; j <= B.length; j++) {
      cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (A[i - 1] === B[j - 1] ? 0 : 1));
    }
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
 * 從 OCR 結果找出畫面上的海克斯卡。至少要有兩張卡、而且大致在同一高度才算選卡中，
 * 避免畫面上剛好出現一個名稱（聊天、技能說明）就誤判。結果由左到右。
 */
export function matchCards(lines: OcrLine[], cands: Candidate[]): Card[] {
  const names = cands.map((c) => ({ id: c.id, n: norm(c.name) })).filter((c) => c.n);
  const found = new Map<number, { card: Card; d: number }>();
  for (const line of lines) {
    const t = norm(line.text);
    if (!t) continue;
    let best: { id: number; d: number } | null = null;
    for (const c of names) {
      const d = score(t, c.n);
      if (d !== null && (!best || d < best.d)) best = { id: c.id, d };
    }
    if (!best) continue;
    const card = { id: best.id, cx: line.x + line.w / 2, top: line.y, h: line.h };
    const old = found.get(best.id);
    if (!old || best.d < old.d) found.set(best.id, { card, d: best.d });
  }
  const cards = [...found.values()].map((f) => f.card);
  if (cards.length < 2) return [];
  // 以出現最多的高度為準，留下同一排的卡
  const row = cards
    .map((c) => cards.filter((o) => Math.abs(o.top - c.top) < 0.04))
    .sort((a, b) => b.length - a.length)[0];
  if (row.length < 2) return [];
  return row.sort((a, b) => a.cx - b.cx).slice(0, 4);
}

export interface Rated {
  id: number;
  tier: number;
  popular: number;
}

/** 三張裡推薦哪張：tier 最好（0 = S；5 = 樣本太少當最差），同 tier 看熱門度。沒有資料的不推薦。 */
export function pick(cards: Card[], rated: Rated[]): number | null {
  const r = new Map(rated.map((a) => [a.id, a]));
  const known = cards.map((c) => r.get(c.id)).filter((a): a is Rated => !!a);
  if (!known.length) return null;
  const rank = (a: Rated) => (a.tier >= 5 ? 9 : a.tier);
  known.sort((a, b) => rank(a) - rank(b) || b.popular - a.popular);
  return known[0].id;
}
